//! Media admission and retrieval always use the authenticated grant.
use super::{common::*, dto::ErrorCode, inference::Credential, moderation};
use crate::media::capability;
use axum::{
    Router,
    extract::{DefaultBodyLimit, Multipart, OriginalUri},
    http::Method,
    routing::{get, post},
};
use gateway::meter::{CallOperation, spec};
use gateway::{
    chat::Invocation,
    media::{PollClaim, ResultData, VideoQueue},
};
use ledger::MeterSpec;
use providers::media::{self, Client, Failure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use storage::pg::{
    Command,
    production::{Access, Job},
};

pub(super) mod audio;
mod realtime;
pub(crate) mod video;
mod voice;

crate::substate! {
    MediaClient {
        integrations: crate::integrations::Configured,
        proxy_routes: storage::ProxyRoutes,
    }
}

crate::substate! {
    MediaLaunch {
        outbound: MediaClient,
        catalog: storage::PgCatalog,
        admission_budget: crate::composition::AdmissionBudget,
        media_jobs: storage::PgMediaJobs,
        screening: crate::moderation::Inspection,
    }
}

crate::substate! {
    MediaStream {
        launch: MediaLaunch,
        downloads: crate::composition::Downloads,
    }
}
const SEEDANCE: &str = "/contents/generations/tasks";
pub(super) fn is_media_path(path: &str) -> bool {
    [
        "/videos",
        "/files",
        "/tts",
        "/stt",
        "/custom-voices",
        "/realtime",
        SEEDANCE,
        "/v3/contents/generations/tasks",
        "/api/v3/contents/generations/tasks",
    ]
    .iter()
    .any(|base| {
        path.strip_prefix(base)
            .is_some_and(|s| s.is_empty() || s.starts_with('/'))
    })
}

pub(super) fn routes() -> Router<Services> {
    let mut routes = Router::new();
    for prefix in ["", "/v1"] {
        routes = routes
            .route(
                &format!("{prefix}/files"),
                post(video::upload).layer(DefaultBodyLimit::max(media::VIDEO_LIMIT + 16384)),
            )
            .route(
                &format!("{prefix}/files/{{id}}"),
                get(video::file).delete(video::delete_file),
            )
            .route(&format!("{prefix}/tts"), post(audio::tts))
            .route(
                &format!("{prefix}/stt"),
                post(audio::stt).layer(DefaultBodyLimit::max(media::AUDIO_LIMIT + 16384)),
            )
            .route(
                &format!("{prefix}/custom-voices"),
                get(voice::list)
                    .post(voice::create)
                    .layer(DefaultBodyLimit::max(media::AUDIO_LIMIT + 16384)),
            )
            .route(
                &format!("{prefix}/custom-voices/{{id}}"),
                get(voice::detail).patch(voice::edit).delete(voice::delete),
            )
            .route(
                &format!("{prefix}/custom-voices/{{id}}/audio"),
                get(voice::preview),
            )
            .route(&format!("{prefix}/realtime"), get(realtime::connect));
        for action in ["", "/generations", "/edits", "/extensions"] {
            let path = format!("{prefix}/videos{action}");
            routes = routes
                .route(&path, post(video::create))
                .route(&format!("{path}/{{id}}"), get(video::status))
                .route(&format!("{path}/{{id}}/content"), get(video::content));
        }
    }
    for prefix in ["", "/v1", "/v3", "/api/v3"] {
        let path = format!("{prefix}{SEEDANCE}");
        routes = routes
            .route(&path, post(video::create))
            .route(
                &format!("{path}/{{id}}"),
                get(video::status).delete(video::cancel),
            )
            .route(&format!("{path}/{{id}}/content"), get(video::content));
    }
    routes
}

async fn client(
    outbound: &MediaClient,
    access: &mut Access,
    alias: &str,
    operation: &str,
    upstream: Option<&str>,
) -> Result<Client> {
    crate::media::client(
        outbound
            .integrations
            .as_ref()
            .ok_or(ErrorCode::Unsatisfied)?,
        &outbound.proxy_routes,
        access,
        alias,
        operation,
        upstream,
    )
    .await
}

struct Request<'a> {
    operation: &'static str,
    model: &'a str,
    meter: MeterSpec,
    bound: Option<u32>,
    voice: Option<&'a storage::pg::voices::Voice>,
    prompt: Option<&'a str>,
}

type Intent = gateway::media::Launch<(Job, Client)>;

async fn uses_grok(catalog_store: &storage::PgCatalog, i: &Invocation) -> Result<bool> {
    Ok(catalog_store
        .groups(Some(i.group))
        .await?
        .first()
        .is_some_and(|g| g.platform == "grok"))
}

async fn begin(
    launch: &MediaLaunch,
    i: &Invocation,
    mut cmd: Command,
    r: Request<'_>,
) -> Result<Intent> {
    let _permit = launch
        .admission_budget
        .0
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let grok_video = r.meter == MeterSpec::VIDEO;
    let op = if grok_video {
        "video"
    } else {
        capability(r.operation)
    };
    let (provider, model) = launch
        .outbound
        .integrations
        .as_ref()
        .and_then(|c| {
            c.upstream.oauth.iter().find_map(|(name, p)| {
                p.route(r.model, op)
                    .filter(|(protocol, _)| {
                        if grok_video {
                            p.upstream() == Some("grok")
                        } else {
                            matches!(protocol, providers::connector::Protocol::Media)
                        }
                    })
                    .map(|(_, m)| (name, m))
            })
        })
        .ok_or(ErrorCode::Unsatisfied)?;
    let bound = r.bound.unwrap_or(model.context_tokens);
    if bound == 0 || (!grok_video && bound > model.context_tokens) {
        return Err(ErrorCode::InvalidInput);
    }
    let mut catalog = launch
        .catalog
        .catalog_for(i.group, r.model, None, r.meter)
        .await?;
    if catalog
        .basis_name
        .as_deref()
        .is_some_and(|s| s != model.upstream)
    {
        return Err(ErrorCode::Unsatisfied);
    }
    catalog.require_provider(provider);
    if let Some(v) = r.voice {
        catalog
            .selection
            .candidates
            .retain(|a| a.get() == v.account_id);
    }
    launch
        .catalog
        .personalize(&mut catalog, i, None, None)
        .await?;
    let plan = catalog.into_plan(i.clone(), op == "realtime", bound, None)?;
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
    cmd.target = Some(i.id.get());
    let start = launch.media_jobs.start_media(
        cmd,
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
            r.model,
            op,
            Some(&job.upstream),
        )
        .await?;
        Ok((job, c))
    })
    .await
}

async fn failed(jobs: &storage::PgMediaJobs, id: i64, error: Failure) -> Result<()> {
    let data = crate::media::failure(error).into();
    jobs.finish_media(
        PollClaim {
            call: id.try_into()?,
            generation: 0,
        },
        data,
    )
    .await?;
    Err(ErrorCode::Upstream)
}

async fn publish(
    jobs: &storage::PgMediaJobs,
    integrations: &crate::integrations::Configured,
    job: &Job,
    units: u32,
    mime: &str,
    data: Vec<u8>,
) -> Result<()> {
    let sealed = integrations
        .as_ref()
        .ok_or(ErrorCode::Unavailable)?
        .upstream
        .seal(format!("media/{}", job.id).as_bytes(), data)?;
    jobs.finish_media(
        job.poll_claim()?,
        ResultData::Output {
            units,
            mime,
            sealed,
        },
    )
    .await?;
    Ok(())
}

async fn download(
    jobs: &storage::PgMediaJobs,
    integrations: &crate::integrations::Configured,
    downloads: &crate::composition::Downloads,
    i: &Invocation,
    id: i64,
    operation: &str,
) -> Result<Response> {
    let _permit = downloads.0.try_acquire().map_err(|_| ErrorCode::Capacity)?;
    let artifact = jobs.artifact(i, id, true).await?;
    if capability(&artifact.operation) != operation {
        return Err(ErrorCode::NotFound);
    }
    if artifact.state != "settled" {
        return Err(ErrorCode::Conflict);
    }
    let mut sealed = artifact.sealed.ok_or(ErrorCode::NotFound)?;
    let data = integrations
        .as_ref()
        .ok_or(ErrorCode::Unavailable)?
        .upstream
        .open(format!("media/{id}").as_bytes(), &mut sealed)?;
    Ok((
        [
            (
                "content-type",
                artifact.mime.ok_or(ErrorCode::NotFound)?.as_str(),
            ),
            ("cache-control", "private, no-store"),
            ("x-content-type-options", "nosniff"),
        ],
        data.to_vec(),
    )
        .into_response())
}
