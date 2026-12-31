//! Media admission and retrieval always use the authenticated grant.
use super::{common::*, dto::ErrorCode, inference::Credential, moderation};
use axum::{
    Router,
    extract::{DefaultBodyLimit, Multipart, OriginalUri},
    http::Method,
    routing::{get, post},
};
use gateway::chat::Invocation;
use gateway::meter::{CallOperation, spec};
use ledger::{Dimension, MeterSpec};
use providers::media::{self, Client, Failure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use storage::pg::{
    Command,
    production::{Access, Job, ResultData},
};

pub(super) mod audio;
mod realtime;
pub(crate) mod video;
mod voice;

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
    app: &Services,
    access: &mut Access,
    alias: &str,
    operation: &str,
    upstream: Option<&str>,
) -> Result<Client> {
    let config = app.integrations().ok_or(ErrorCode::Unsatisfied)?;
    let provider = config
        .oauth
        .get(&access.provider)
        .ok_or(ErrorCode::Unsatisfied)?;
    let (_, model) = provider
        .route(alias, operation)
        .ok_or(ErrorCode::Unsatisfied)?;
    if upstream.is_some_and(|u| u != model.upstream) {
        return Err(ErrorCode::Unsatisfied);
    }
    let tokens = config.tokens(
        access.owner_id,
        provider,
        std::mem::take(&mut access.sealed),
    )?;
    if tokens.expires_at.is_none_or(|at| at <= chrono::Utc::now()) {
        return Err(ErrorCode::Forbidden);
    }
    let (provider, _) = config.routed(&app.store, provider, &access.egress).await?;
    Ok(Client::new(provider, tokens))
}

fn capability(operation: &str) -> &str {
    match operation {
        "generations" | "extensions" | "edits" => "videos",
        other => other,
    }
}

struct Request<'a> {
    operation: &'static str,
    model: &'a str,
    meter: MeterSpec,
    bound: Option<u32>,
    voice: Option<&'a storage::pg::voices::Voice>,
    prompt: Option<&'a str>,
}

struct Intent {
    id: i64,
    dispatch: Option<(Job, Client)>,
}

async fn uses_grok(app: &Services, i: &Invocation) -> Result<bool> {
    Ok(app
        .store
        .groups(Some(i.group.get()))
        .await?
        .first()
        .is_some_and(|g| g.platform == "grok"))
}

async fn begin(app: &Services, i: &Invocation, mut cmd: Command, r: Request<'_>) -> Result<Intent> {
    let _permit = app
        .admission_budget
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let grok_video = r.meter == MeterSpec::VIDEO;
    let op = if grok_video {
        "video"
    } else {
        capability(r.operation)
    };
    let (provider, model) = app
        .integrations()
        .and_then(|c| {
            c.oauth.iter().find_map(|(name, p)| {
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
    let mut catalog = app
        .store
        .catalog_for(i.group.get(), r.model, None, r.meter)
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
    app.store.personalize(&mut catalog, i, None, None).await?;
    let plan = catalog.into_plan(i.clone(), op == "realtime", bound, None)?;
    if let Some(prompt) = r.prompt {
        moderation::inspect(
            app,
            i,
            None,
            plan.candidate(None).map(|a| a.get()),
            moderation::Material::Media(prompt, None),
        )
        .await?;
    }
    cmd.target = Some(i.id.get());
    let (id, fresh) = app
        .store
        .start_media(
            cmd,
            &plan,
            provider,
            &model.upstream,
            r.operation,
            r.voice.map(|v| v.binding_id),
        )
        .await?;
    if !fresh {
        return Ok(Intent { id, dispatch: None });
    }
    let prepare = async {
        let mut job = app.store.media_job(id).await?;
        let c = client(app, &mut job.access, r.model, op, Some(&job.upstream)).await?;
        Ok((job, c))
    }
    .await;
    match prepare {
        Ok(dispatch) => Ok(Intent {
            id,
            dispatch: Some(dispatch),
        }),
        Err(e) => {
            app.store.finish_media(id, 0, ResultData::NotSent).await?;
            Err(e)
        }
    }
}

async fn failed(app: &Services, id: i64, error: Failure) -> Result<()> {
    let data = match error {
        Failure::Rejected => ResultData::Rejected,
        Failure::NotSent => ResultData::NotSent,
        Failure::Unknown => ResultData::Unknown,
    };
    app.store.finish_media(id, 0, data).await?;
    Err(ErrorCode::Upstream)
}

async fn publish(app: &Services, job: &Job, units: u32, mime: &str, data: Vec<u8>) -> Result<()> {
    let sealed = app
        .integrations()
        .ok_or(ErrorCode::Unavailable)?
        .seal(format!("media/{}", job.id).as_bytes(), data)?;
    app.store
        .finish_media(
            job.id,
            job.claim,
            ResultData::Output {
                units,
                mime,
                sealed,
            },
        )
        .await?;
    Ok(())
}

async fn download(app: &Services, i: &Invocation, id: i64, operation: &str) -> Result<Response> {
    let _permit = app
        .downloads
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let artifact = app.store.artifact(i, id, true).await?;
    if capability(&artifact.operation) != operation {
        return Err(ErrorCode::NotFound);
    }
    if artifact.state != "settled" {
        return Err(ErrorCode::Conflict);
    }
    let mut sealed = artifact.sealed.ok_or(ErrorCode::NotFound)?;
    let data = app
        .integrations()
        .ok_or(ErrorCode::Unavailable)?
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
