use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    media: bool,
    team: Option<String>,
    free_calls: Option<i32>,
    #[serde(default)]
    reset: bool,
}

pub async fn policy(
    State(app): State<Services>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Value>> {
    let p = app.store.grok_policy(id).await?;
    Ok(Json(
        json!({"media":p.media,"team":p.team,"free_calls":p.free_calls,"used":p.used,"reset_at":p.reset_at}),
    ))
}

pub async fn set_policy(
    State(app): State<Services>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(p): Json<Policy>,
) -> Result<StatusCode> {
    if p.free_calls.is_some_and(|n| n < 0)
        || p.team
            .as_deref()
            .is_some_and(|t| t.is_empty() || t.trim() != t || t.len() > 128)
    {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = command(actor.id, &headers, "grok_policy", Some(id), &p)?;
    app.store
        .set_grok_policy(
            cmd,
            actor.revision,
            p.media,
            p.team.map(digest),
            p.free_calls,
            p.reset,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

use axum::extract::{
    Multipart,
    ws::{Message, WebSocketUpgrade},
};
use wire::native::action::{Action, Kind};

pub async fn speech(
    app: Services,
    material: Credential,
    headers: HeaderMap,
    invocation: chat::Invocation,
    input: super::super::av::audio::Speech,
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
        app,
        headers,
        material,
        invocation,
        Action::new(Kind::Tts, input.model, body).input(),
    )
    .await
}

pub async fn transcription(
    app: Services,
    material: Credential,
    invocation: chat::Invocation,
    headers: HeaderMap,
    mut form: Multipart,
) -> Result<Response> {
    let (mut model, mut file, mut language) = (None, None, None);
    while let Some(part) = form
        .next_field()
        .await
        .map_err(|_| ErrorCode::InvalidInput)?
    {
        match part.name() {
            Some("model") if model.is_none() => {
                model = Some(part.text().await.map_err(|_| ErrorCode::InvalidInput)?)
            }
            Some("language") if language.is_none() => {
                language = Some(part.text().await.map_err(|_| ErrorCode::InvalidInput)?)
            }
            Some("file") if file.is_none() => {
                let bytes = part.bytes().await.map_err(|_| ErrorCode::InvalidInput)?;
                if bytes.is_empty() {
                    return Err(ErrorCode::InvalidInput);
                }
                file = Some(bytes.to_vec());
            }
            _ => return Err(ErrorCode::InvalidInput),
        }
    }
    let mut a = Action::new(
        Kind::Stt,
        model.ok_or(ErrorCode::InvalidInput)?,
        json!({"language":language}),
    );
    a.file = Some(file.ok_or(ErrorCode::InvalidInput)?);
    run_authenticated(app, headers, material, invocation, a.input()).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Video {
    model: String,
    prompt: String,
    duration: u32,
}

pub async fn video(
    app: Services,
    material: Credential,
    invocation: chat::Invocation,
    headers: HeaderMap,
    input: Video,
) -> Result<Response> {
    if input.prompt.trim().is_empty()
        || input.prompt.len() > 8192
        || !(1..=15).contains(&input.duration)
    {
        return Err(ErrorCode::InvalidInput);
    }
    let mut a = Action::new(
        Kind::Video,
        input.model,
        json!({"prompt":input.prompt,"duration":input.duration}),
    );
    a.seconds = input.duration;
    run_authenticated(app, headers, material, invocation, a.input()).await
}

pub async fn voice(
    app: Services,
    material: Credential,
    invocation: chat::Invocation,
    model: String,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    let pending = app.tasks.token();
    Ok(ws.max_message_size(256*1024).max_frame_size(256*1024).on_upgrade(move|mut socket| async move{
        let _pending=pending;
        let (tx,rx)=mpsc::channel(8);
        let input=Action::new(Kind::Realtime,model,json!({})).input();
        let Ok((_,mut replies))=invoke(&app,&material,invocation,input,false,None,Some(rx)).await else{return};
        loop {
            tokio::select! {
                received=socket.recv()=>match received{
                    Some(Ok(Message::Text(frame)))=>if tx.try_send(frame.to_string()).is_err(){break},
                    Some(Ok(Message::Ping(_)|Message::Pong(_)))=>continue,
                    _=>break,
                },
                reply=replies.recv()=>{
                    let Some(Ok(bytes))=reply else{break};
                    let Ok(text)=String::from_utf8(bytes) else{break};
                    if !matches!(timeout(Duration::from_secs(5),socket.send(Message::Text(text.into()))).await,Ok(Ok(()))){break}
                }
            }
        }
    }))
}
