use crate::{Error, moderation, sealing::Sealer, upstream::Connections};
use application::catalog::Read as _;
use application::write::WriteMeta;
use gateway::{
    chat::Invocation,
    media::{
        self,
        admission::{self, MediaOperation},
    },
};
use ledger::MeterSpec;
use providers::media::Client;
use std::sync::Arc;
use storage::pg::production::{Access, Job};
use tokio::sync::Semaphore;

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone)]
pub struct Transport {
    pub connections: Arc<Connections>,
    pub sealing: Arc<Sealer>,
}

#[derive(Clone)]
pub struct MediaClient {
    pub transport: Option<Transport>,
    pub proxy_routes: storage::ProxyRoutes,
}

#[derive(Clone)]
pub struct MediaLaunch {
    pub outbound: MediaClient,
    pub catalog: storage::PgCatalog,
    pub admission_budget: Arc<Semaphore>,
    pub media_jobs: storage::PgMediaJobs,
    pub screening: crate::moderation::Inspection,
}

pub async fn client(
    outbound: &MediaClient,
    access: &mut Access,
    alias: &str,
    operation: &str,
    upstream: Option<&str>,
) -> Result<Client> {
    let config = outbound.transport.as_ref().ok_or(Error::Unsatisfied)?;
    super::client(
        &config.connections,
        &config.sealing,
        &outbound.proxy_routes,
        access,
        alias,
        operation,
        upstream,
    )
    .await
}

pub struct Request<'a> {
    pub operation: MediaOperation,
    pub model: &'a str,
    pub meter: MeterSpec,
    pub bound: Option<u32>,
    pub voice: Option<&'a storage::pg::voices::Voice>,
    pub prompt: Option<&'a str>,
}

pub type Intent = media::Launch<(Job, Client)>;

pub async fn uses_grok(catalog_store: &storage::PgCatalog, i: &Invocation) -> Result<bool> {
    Ok(catalog_store
        .groups(Some(i.group))
        .await?
        .first()
        .is_some_and(|g| g.platform == "grok"))
}

pub async fn begin(
    launch: &MediaLaunch,
    i: &Invocation,
    meta: WriteMeta,
    r: Request<'_>,
) -> Result<Intent> {
    let _permit = launch
        .admission_budget
        .try_acquire()
        .map_err(|_| Error::Capacity)?;
    let op = r.operation.capability();
    let config = launch
        .outbound
        .transport
        .as_ref()
        .ok_or(Error::Unsatisfied)?;
    let mut catalog = launch
        .catalog
        .catalog_for(i.group, r.model, None, r.meter)
        .await?;
    let context = launch
        .catalog
        .selection_context(&catalog.route.model, i, None, None)
        .await?;
    catalog
        .personalize(context, false)
        .map_err(|_| Error::Unsatisfied)?;
    let owner = r.voice.map(|v| v.account_id.try_into()).transpose()?;
    let (provider, model) = admission::select(&catalog, owner, |name| {
        let (provider, upstream) = config.connections.oauth.get_key_value(name)?;
        let (protocol, model) = upstream.route(&catalog.route.model, op)?;
        let supports = if matches!(r.operation, MediaOperation::GrokVideo) {
            upstream.upstream() == Some("grok")
        } else {
            matches!(protocol, providers::connector::Protocol::Media)
        };
        supports.then_some((model.upstream.as_str(), (provider, model)))
    })
    .ok_or(Error::Unsatisfied)?;
    let bound = r
        .operation
        .bound(r.bound, model.context_tokens)
        .map_err(|_| Error::InvalidInput)?;
    let target = admission::Target {
        provider,
        upstream: &model.upstream,
        account: owner,
    };
    let plan = admission::plan(catalog, i.clone(), Some(target), op == "realtime", bound)
        .map_err(|_| Error::Unsatisfied)?;
    if let Some(prompt) = r.prompt {
        moderation::inspect(
            &launch.screening,
            i,
            None,
            plan.candidate(None).map(|a| a.get()),
            moderation::Material::Media(prompt, None),
        )
        .await?;
    }
    let start = launch.media_jobs.start_media(
        meta,
        &plan,
        provider,
        &model.upstream,
        r.operation,
        r.voice.map(|v| v.binding_id),
    );
    gateway::MediaJobs::launch(&launch.media_jobs, i.id, start, async |id| {
        let mut job = launch.media_jobs.media_job(id).await?;
        let c = client(
            &launch.outbound,
            &mut job.access,
            &job.model,
            op,
            Some(&job.upstream),
        )
        .await?;
        Ok((job, c))
    })
    .await
}
