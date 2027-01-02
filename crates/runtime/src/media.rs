//! Provider adapters for durable jobs. The scheduler owns no request state.
use crate::{Error, sealing::Sealer, upstream::Connections};
use gateway::media::jobs::{Access, Pending, Remote};
use gateway::{
    MediaJobs,
    media::{BatchReader, BatchStatus, Failure, ImageSubmission},
};
use providers::media::Client;
use std::sync::Arc;
use storage::{PgMediaJobs, ProxyRoutes};
use tokio::time::{Duration, sleep, timeout};
use tokio_util::sync::CancellationToken;

pub mod admission;
pub mod artifacts;
pub mod audio;
pub mod images;
pub mod realtime;
mod video;
pub mod voices;

pub struct Runtime {
    pub jobs: PgMediaJobs,
    pub config: Arc<Connections>,
    pub sealing: Arc<Sealer>,
    pub routes: ProxyRoutes,
    pub downloads: Arc<tokio::sync::Semaphore>,
    pub shutdown: CancellationToken,
}

impl Runtime {
    pub fn workers(self) -> impl Iterator<Item = (&'static str, impl Future<Output = ()>)> {
        let mut work = vec![Work::Video];
        if providers::models::Directory::new(&self.config.oauth).has_images() {
            work.extend([Work::Image, Work::Image, Work::Batch]);
        }
        let runtime = Arc::new(self);
        work.into_iter().map(move |work| {
            let name = match work {
                Work::Image => "image producer",
                Work::Batch => "image batch poller",
                Work::Video => "video poller",
            };
            (name, runtime.clone().run(work))
        })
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

fn download_error(error: gateway::media::DownloadError) -> Error {
    match error {
        gateway::media::DownloadError::Pending => Error::Conflict,
        gateway::media::DownloadError::Missing => Error::Missing,
    }
}

fn failure(error: providers::media::Failure) -> Failure {
    use providers::media::Failure as Source;
    match error {
        Source::NotSent => Failure::NotSent,
        Source::Rejected => Failure::Rejected,
        Source::Unknown => Failure::Unknown,
    }
}

async fn client(
    config: &Connections,
    sealing: &Sealer,
    routes: &ProxyRoutes,
    access: &mut Access,
    alias: &str,
    operation: &str,
    upstream: Option<&str>,
) -> Result<Client, Error> {
    let provider = config.oauth.get(&access.provider).ok_or(Error::Denied)?;
    let (_, model) = provider.route(alias, operation).ok_or(Error::Denied)?;
    if upstream.is_some_and(|u| u != model.upstream) {
        return Err(Error::Denied);
    }
    let tokens = sealing
        .tokens(
            access.owner_id,
            provider,
            std::mem::take(&mut access.sealed),
        )
        .map_err(crate::error::oauth)?;
    if !tokens.valid_at(chrono::Utc::now()) {
        return Err(Error::Forbidden);
    }
    let (provider, _) = config
        .routed(routes, provider, &access.egress)
        .await
        .map_err(crate::error::oauth)?;
    Ok(Client::new(provider, tokens))
}

async fn produce(app: &Runtime, mut job: Pending) -> Result<ImageSubmission, Failure> {
    use providers::images::ImageFailure;
    let config = &app.config;
    let provider = config.oauth.get(&job.provider).ok_or(Failure::NotSent)?;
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
    let prompt = app
        .sealing
        .open(context.as_bytes(), &mut job.sealed)
        .map_err(|_| Failure::NotSent)?;
    let (prompt, source) = gateway::media::images::Input::decode(prompt).ok_or(Failure::NotSent)?;
    let (client, _) = config
        .routed(&app.routes, provider, &policy)
        .await
        .map_err(|_| Failure::NotSent)?;
    let tokens = app
        .sealing
        .tokens(root, &client, sealed)
        .map_err(|_| Failure::NotSent)?;
    let client = client
        .with_overrides(&headers, job.account, job.call.get())
        .map_err(|_| Failure::NotSent)?;
    if job.protocol != "images" {
        let client = providers::media::Client::new(client, tokens);
        let batch = client
            .batch(&job.protocol, job.call.get())
            .map_err(|_| Failure::NotSent)?;
        let input = batch
            .upload(prompt, source)
            .await
            .map_err(|_| Failure::NotSent)?;
        if app
            .jobs
            .index_batch_input(job.call.get(), &input)
            .await
            .is_err()
        {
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
    let output = tokio::task::spawn_blocking(move || providers::images::clean_output(bytes, grok))
        .await
        .map_err(|_| Failure::Unknown)?
        .ok_or(Failure::Unknown)?;
    Ok(ImageSubmission::Output(images::seal_image(
        &app.sealing,
        job.call.get(),
        output,
    )?))
}

struct Reader {
    client: providers::media::Client,
    protocol: String,
    id: i64,
    sealing: Arc<Sealer>,
}

async fn open(app: &Runtime, remote: Remote) -> Result<Reader, ()> {
    let config = &app.config;
    let access = remote.access;
    let provider = config.oauth.get(&access.provider).ok_or(())?;
    provider.route(&remote.model, &remote.protocol).ok_or(())?;
    let tokens = app
        .sealing
        .tokens(access.owner_id, provider, access.sealed)
        .map_err(|_| ())?;
    let (origin, _) = config
        .routed(&app.routes, provider, &access.egress)
        .await
        .map_err(|_| ())?;
    let client = providers::media::Client::new(origin, tokens);
    Ok(Reader {
        client,
        protocol: remote.protocol,
        id: remote.call.get(),
        sealing: app.sealing.clone(),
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
                .ok_or(Failure::Unknown)
                .and_then(|output| images::seal_image(&self.sealing, self.id, output)),
        )
    }
}
