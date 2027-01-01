//! Media admission and retrieval always use the authenticated grant.
use super::{common::*, dto::ErrorCode, inference::Credential};
use axum::{
    Router,
    extract::{DefaultBodyLimit, Multipart, OriginalUri},
    routing::{delete, get, patch, post},
};
use gateway::chat::Invocation;
use gateway::media::admission::MediaOperation;
use gateway::media::admission::capability;
use gateway::meter::{CallOperation, spec};
use ledger::MeterSpec;
use providers::media::{self, Client};
use runtime::media::admission::{Intent, Request, Transport, begin, client, uses_grok};
pub(crate) use runtime::media::admission::{MediaClient, MediaLaunch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use storage::pg::production::Job;

pub(super) mod audio;
mod grok;
mod realtime;
pub(crate) mod video;
mod voice;

#[derive(Clone)]
pub(crate) struct MediaStream {
    pub(crate) launch: MediaLaunch,
    pub(crate) downloads: crate::composition::Downloads,
}

pub(super) fn routes(
    db: &storage::PgPools,
    invocation_access: super::inference::InvocationAccess,
    media_stream: MediaStream,
    live_calls: super::inference::LiveCalls,
) -> Router {
    let media_launch = media_stream.launch.clone();
    let media_client = media_launch.outbound.clone();
    let transport = media_client.transport.clone();
    let inference = live_calls.engine.clone();
    let downloads = media_stream.downloads.clone();
    let voice_service = voice::VoiceService {
        outbound: media_client.clone(),
        voices: db.voices(),
    };
    let files = post(video::upload)
        .with_state((
            invocation_access.clone(),
            downloads.clone(),
            transport.clone(),
            db.media_jobs(),
        ))
        .layer(DefaultBodyLimit::max(media::VIDEO_LIMIT + 16384));
    let file = get(video::file)
        .with_state((
            invocation_access.clone(),
            transport.clone(),
            db.media_jobs(),
            downloads.clone(),
        ))
        .merge(delete(video::delete_file).with_state((invocation_access.clone(), db.media_jobs())));
    let speech = post(audio::tts).with_state((
        invocation_access.clone(),
        inference.clone(),
        db.voices(),
        media_stream.clone(),
    ));
    let transcription = post(audio::stt)
        .with_state((invocation_access.clone(), inference, media_stream.clone()))
        .layer(DefaultBodyLimit::max(media::AUDIO_LIMIT + 16384));
    let voices = get(voice::list)
        .with_state((invocation_access.clone(), db.voices()))
        .merge(post(voice::create).with_state((
            invocation_access.clone(),
            voice_service.clone(),
            downloads.clone(),
        )))
        .layer(DefaultBodyLimit::max(media::AUDIO_LIMIT + 16384));
    let voice = get(voice::detail)
        .with_state((invocation_access.clone(), db.voices()))
        .merge(patch(voice::edit).with_state((invocation_access.clone(), voice_service.clone())))
        .merge(
            delete(voice::delete).with_state((invocation_access.clone(), voice_service.clone())),
        );
    let preview = get(voice::preview).with_state((
        invocation_access.clone(),
        voice_service,
        downloads.clone(),
    ));
    let realtime = get(realtime::connect).with_state((live_calls, media_launch));
    let create = post(video::create).with_state((invocation_access.clone(), media_stream));
    let status = get(video::status).with_state((invocation_access.clone(), db.media_jobs()));
    let content = get(video::content).with_state((
        invocation_access.clone(),
        db.media_jobs(),
        transport,
        downloads,
    ));
    let seedance_status = status.clone().merge(delete(video::cancel).with_state((
        invocation_access,
        media_client,
        db.media_jobs(),
    )));
    let mut router = Router::new();
    for prefix in ["", "/v1"] {
        router = router
            .route(&format!("{prefix}/files"), files.clone())
            .route(&format!("{prefix}/files/{{id}}"), file.clone())
            .route(&format!("{prefix}/tts"), speech.clone())
            .route(&format!("{prefix}/stt"), transcription.clone())
            .route(&format!("{prefix}/custom-voices"), voices.clone())
            .route(&format!("{prefix}/custom-voices/{{id}}"), voice.clone())
            .route(
                &format!("{prefix}/custom-voices/{{id}}/audio"),
                preview.clone(),
            )
            .route(&format!("{prefix}/realtime"), realtime.clone());
        for action in ["", "/generations", "/edits", "/extensions"] {
            let path = format!("{prefix}/videos{action}");
            router = router
                .route(&path, create.clone())
                .route(&format!("{path}/{{id}}"), status.clone())
                .route(&format!("{path}/{{id}}/content"), content.clone());
        }
    }
    for prefix in ["", "/v1", "/v3", "/api/v3"] {
        let path = format!("{prefix}{}", api::http::media::SEEDANCE);
        router = router
            .route(&path, create.clone())
            .route(&format!("{path}/{{id}}"), seedance_status.clone())
            .route(&format!("{path}/{{id}}/content"), content.clone());
    }
    router
}

async fn download(
    jobs: &storage::PgMediaJobs,
    transport: &Option<Transport>,
    downloads: &crate::composition::Downloads,
    i: &Invocation,
    id: i64,
    operation: &str,
) -> Result<Response> {
    let _permit = downloads.0.try_acquire().map_err(|_| ErrorCode::Capacity)?;
    let (mime, data) =
        runtime::media::artifacts::get(jobs, transport.as_ref(), i, id, operation).await?;
    Ok(api::http::media::download(mime, data))
}
