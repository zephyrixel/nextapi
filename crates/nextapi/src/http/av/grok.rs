use super::*;
use crate::http::inference::InvocationCredential as _;
use crate::http::inference::run_authenticated;
use gateway::chat;

use axum::extract::{Multipart, ws::WebSocketUpgrade};
use wire::native::action::{Action, Kind};

pub async fn speech(
    engine: crate::invoke::Driver,
    material: Credential,
    headers: HeaderMap,
    invocation: chat::Invocation,
    input: super::audio::Speech,
) -> Result<Response> {
    if input.voice_id.trim().is_empty() || input.voice_id.len() > 128 {
        return Err(ErrorCode::InvalidInput);
    }
    let mut body =
        json!({"text":input.text,"voice_id":input.voice_id,"output_format":{"codec":"mp3"}});
    if let Some(lang) = input.language {
        body["language"] = lang.into()
    }
    run_authenticated(
        engine,
        headers,
        material,
        invocation,
        Action::new(Kind::Tts, input.model, body).input(),
    )
    .await
}

pub async fn transcription(
    engine: crate::invoke::Driver,
    material: Credential,
    invocation: chat::Invocation,
    headers: HeaderMap,
    form: Multipart,
) -> Result<Response> {
    let input = api::http::media::audio::transcription(form).await?;
    run_authenticated(engine, headers, material, invocation, input).await
}

pub async fn voice(
    engine: crate::invoke::Driver,
    tasks: tokio_util::task::TaskTracker,
    material: Credential,
    invocation: chat::Invocation,
    model: String,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    Ok(api::http::media::realtime::upgrade(
        ws,
        tasks,
        move |input| async move {
            let request = Action::new(Kind::Realtime, model, json!({})).input();
            let (_, replies) = material
                .request(&engine, request)
                .start(material.command(invocation), false, Some(input))
                .ok()?;
            Some(replies)
        },
    ))
}
