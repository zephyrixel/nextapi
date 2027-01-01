//! Provider adapters for durable jobs. The scheduler owns no request state.
use crate::{http::dto::ErrorCode, integrations::Integrations};
use gateway::{
    MediaJobs,
    media::{BatchReader, BatchStatus, Failure, ImageSubmission},
};
use providers::media::Client;
use std::sync::Arc;
use storage::{
    PgMediaJobs,
    pg::{media::Pending, production::Access, proxies::ProxyRoutes},
};
use tokio::time::{Duration, sleep, timeout};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub mod video;

pub struct Runtime {
    pub jobs: PgMediaJobs,
    pub config: Arc<Integrations>,
    pub routes: ProxyRoutes,
    pub downloads: Arc<tokio::sync::Semaphore>,
    pub shutdown: CancellationToken,
}

impl Runtime {
    pub fn start(self, tasks: &TaskTracker) {
        let runtime = Arc::new(self);
        let i = &runtime.config;
        if i.upstream.oauth.values().any(|p| {
            p.models().keys().any(|alias| {
                ["images", "gemini_batch", "vertex_batch"]
                    .iter()
                    .any(|op| p.route(alias, op).is_some())
            })
        }) {
            for _ in 0..2 {
                tasks.spawn(runtime.clone().run(Work::Image));
            }
            tasks.spawn(runtime.clone().run(Work::Batch));
        }
        tasks.spawn(runtime.run(Work::Video));
    }

    async fn run(self: Arc<Self>, work: Work) {
        let delay = match work {
            Work::Image => Duration::from_millis(500),
            Work::Batch => Duration::from_secs(5),
            Work::Video => Duration::from_secs(2),
        };
        while !self.shutdown.is_cancelled() {
            let result = match work {
                Work::Image => {
                    MediaJobs::produce(&self.jobs, async |job| produce(&self, job).await).await
                }
                Work::Batch => {
                    MediaJobs::poll_batch(&self.jobs, async |remote| open(&self, remote).await.ok())
                        .await
                }
                Work::Video => {
                    MediaJobs::poll_video(&self.jobs, async |mut job| {
                        timeout(Duration::from_secs(80), video::poll(&self, &mut job))
                            .await
                            .ok()?
                            .ok()?
                    })
                    .await
                }
            };
            if !matches!(result, Ok(true)) {
                if result.is_err() {
                    eprintln!("media job awaiting recovery");
                }
                tokio::select! {_=self.shutdown.cancelled()=>break,_=sleep(delay)=>{}}
            }
        }
    }
}
enum Work {
    Image,
    Batch,
    Video,
}

pub fn failure(error: providers::media::Failure) -> Failure {
    use providers::media::Failure as Source;
    match error {
        Source::NotSent => Failure::NotSent,
        Source::Rejected => Failure::Rejected,
        Source::Unknown => Failure::Unknown,
    }
}

pub(crate) async fn client(
    config: &Integrations,
    routes: &ProxyRoutes,
    access: &mut Access,
    alias: &str,
    operation: &str,
    upstream: Option<&str>,
) -> Result<Client, ErrorCode> {
    let provider = config
        .upstream
        .oauth
        .get(&access.provider)
        .ok_or(ErrorCode::Unsatisfied)?;
    let (_, model) = provider
        .route(alias, operation)
        .ok_or(ErrorCode::Unsatisfied)?;
    if upstream.is_some_and(|u| u != model.upstream) {
        return Err(ErrorCode::Unsatisfied);
    }
    let tokens = config.upstream.tokens(
        access.owner_id,
        provider,
        std::mem::take(&mut access.sealed),
    )?;
    if tokens.expires_at.is_none_or(|at| at <= chrono::Utc::now()) {
        return Err(ErrorCode::Forbidden);
    }
    let (provider, _) = config
        .upstream
        .routed(routes, provider, &access.egress)
        .await?;
    Ok(Client::new(provider, tokens))
}

pub(crate) fn capability(operation: &str) -> &str {
    match operation {
        "generations" | "extensions" | "edits" => "videos",
        other => other,
    }
}

async fn produce(app: &Runtime, mut job: Pending) -> Result<ImageSubmission, Failure> {
    use providers::images::ImageFailure;
    let config = &app.config;
    let provider = config
        .upstream
        .oauth
        .get(&job.provider)
        .ok_or(Failure::NotSent)?;
    let (_, model) = provider
        .route(&job.alias, &job.protocol)
        .filter(|(_, m)| m.upstream == job.upstream)
        .ok_or(Failure::NotSent)?;
    let context = format!("image/{}/{}", job.batch_id, job.provider);
    let (root, sealed, policy, headers) = app
        .jobs
        .image_material(&job)
        .await
        .map_err(|_| Failure::NotSent)?;
    let prompt = config
        .upstream
        .open(context.as_bytes(), &mut job.sealed)
        .map_err(|_| Failure::NotSent)?;
    let (prompt, source) = match prompt.iter().position(|&b| b == 0) {
        Some(end) => (&prompt[..end], Some(prompt[end + 1..].to_vec())),
        None => (prompt, None),
    };
    let prompt = std::str::from_utf8(prompt).map_err(|_| Failure::NotSent)?;
    let (client, _) = config
        .upstream
        .routed(&app.routes, provider, &policy)
        .await
        .map_err(|_| Failure::NotSent)?;
    let tokens = config
        .upstream
        .tokens(root, &client, sealed)
        .map_err(|_| Failure::NotSent)?;
    let client = client
        .with_overrides(&headers, job.account, job.id)
        .map_err(|_| Failure::NotSent)?;
    if job.protocol != "images" {
        let client = providers::media::Client::new(client, tokens);
        let batch = client
            .batch(&job.protocol, job.id)
            .map_err(|_| Failure::NotSent)?;
        let input = batch
            .upload(prompt, source)
            .await
            .map_err(|_| Failure::NotSent)?;
        if app.jobs.index_batch_input(job.id, &input).await.is_err() {
            let _ = batch.delete(&input).await;
            return Err(Failure::NotSent);
        }
        let remote = batch.submit(&job.upstream, &input).await.map_err(failure)?;
        return Ok(ImageSubmission::Batch(remote));
    }
    let bytes = client
        .generate_png(&tokens, &model.upstream, prompt, source)
        .await
        .map_err(|err| match err {
            ImageFailure::NotSent => Failure::NotSent,
            ImageFailure::Rejected => Failure::Rejected,
            ImageFailure::Uncertain => Failure::Unknown,
        })?;
    let grok = client.upstream() == Some("grok");
    tokio::task::spawn_blocking(move || providers::images::clean_output(bytes, grok))
        .await
        .map_err(|_| Failure::Unknown)?
        .map(ImageSubmission::Output)
        .ok_or(Failure::Unknown)
}

struct Reader {
    client: providers::media::Client,
    protocol: String,
    id: i64,
}

async fn open(app: &Runtime, remote: storage::pg::batch::Remote) -> Result<Reader, ()> {
    let config = &app.config;
    let access = remote.access;
    let provider = config.upstream.oauth.get(&access.provider).ok_or(())?;
    provider.route(&remote.model, &remote.protocol).ok_or(())?;
    let tokens = config
        .upstream
        .tokens(access.owner_id, provider, access.sealed)
        .map_err(|_| ())?;
    let (origin, _) = config
        .upstream
        .routed(&app.routes, provider, &access.egress)
        .await
        .map_err(|_| ())?;
    let client = providers::media::Client::new(origin, tokens);
    Ok(Reader {
        client,
        protocol: remote.protocol,
        id: remote.id,
    })
}

impl BatchReader for Reader {
    async fn delete(&self, name: &str) -> bool {
        let Ok(batch) = self.client.batch(&self.protocol, self.id) else {
            return false;
        };
        batch.delete(name).await.is_ok()
    }
    async fn status(&self, remote: &str) -> Option<BatchStatus> {
        use providers::batch::State;
        let batch = self.client.batch(&self.protocol, self.id).ok()?;
        Some(match batch.status(remote).await.ok()? {
            State::Pending => BatchStatus::Pending,
            State::Failed => BatchStatus::Failed,
            State::Done(name) => BatchStatus::Done(name),
        })
    }
    async fn result(&self, name: &str) -> Option<Result<Vec<u8>, Failure>> {
        let batch = self.client.batch(&self.protocol, self.id).ok()?;
        let bytes = batch.result(name).await.ok()?;
        Some(
            tokio::task::spawn_blocking(move || providers::images::clean_png(bytes))
                .await
                .ok()?
                .ok_or(Failure::Unknown),
        )
    }
}
