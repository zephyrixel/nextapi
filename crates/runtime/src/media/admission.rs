use crate::{Error, moderation};
use application::write::WriteMeta;
use gateway::media::jobs::{Access, Job};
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
use tokio::sync::Semaphore;

type Result<T> = std::result::Result<T, Error>;

use crate::upstream::Transport;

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
    pub downloads: Arc<Semaphore>,
    pub tasks: tokio_util::task::TaskTracker,
}

pub(super) async fn client(
    outbound: &MediaClient,
    access: &mut Access,
    alias: &str,
    operation: &str,
    upstream: Option<&str>,
) -> Result<Client> {
    let config = outbound.transport.as_ref().ok_or(Error::Denied)?;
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

pub(super) struct Request<'a> {
    pub operation: MediaOperation,
    pub model: &'a str,
    pub meter: MeterSpec,
    pub bound: Option<u32>,
    pub voice: Option<&'a gateway::media::voices::Voice>,
    pub prompt: Option<&'a str>,
}

/// Only a newly committed intent gets the resources for a single dispatch.
pub(super) struct Dispatch {
    pub job: Job,
    pub client: Client,
    pub jobs: storage::PgMediaJobs,
    pub sealing: Arc<crate::sealing::Sealer>,
}

pub(super) async fn begin(
    launch: &MediaLaunch,
    i: &Invocation,
    meta: WriteMeta,
    r: Request<'_>,
) -> Result<media::Launch<Dispatch>> {
    let _permit = launch
        .admission_budget
        .try_acquire()
        .map_err(|_| Error::Capacity)?;
    let op = r.operation.capability();
    let config = launch.outbound.transport.as_ref().ok_or(Error::Denied)?;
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
        .map_err(|_| Error::Denied)?;
    let owner = r.voice.map(|v| v.account_id.try_into()).transpose()?;
    let (provider, model) = admission::select(&catalog, owner, |name| {
        let (provider, upstream) = config.connections.oauth.get_key_value(name)?;
        let (protocol, model) = upstream.route(&catalog.route.model, op)?;
        r.operation
            .accepts_upstream(
                upstream.upstream(),
                matches!(protocol, providers::connector::Protocol::Media),
            )
            .then_some((model.upstream.as_str(), (provider, model)))
    })
    .ok_or(Error::Denied)?;
    let bound = r
        .operation
        .bound(r.bound, model.context_tokens)
        .map_err(|_| Error::Invalid)?;
    let target = admission::Target {
        provider,
        upstream: &model.upstream,
        account: owner,
    };
    let plan = admission::plan(
        catalog,
        i.clone(),
        Some(target),
        r.operation.streaming(),
        bound,
    )
    .map_err(|_| Error::Denied)?;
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
        Ok(Dispatch {
            job,
            client: c,
            jobs: launch.media_jobs.clone(),
            sealing: config.sealing.clone(),
        })
    })
    .await
}
