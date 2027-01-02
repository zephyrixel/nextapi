use axum::{
    extract::ws::{Message, WebSocketUpgrade},
    response::Response,
};
use gateway::invoke::delivery::DeliveryError;
use std::{future::Future, time::Duration};
use tokio::{sync::mpsc, time::timeout};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use wire::media::REALTIME_FRAME_LIMIT;

type Replies = mpsc::Receiver<Result<Vec<u8>, DeliveryError>>;

fn upgrade<F>(
    ws: WebSocketUpgrade,
    tasks: TaskTracker,
    shutdown: CancellationToken,
    start: impl FnOnce(mpsc::Receiver<String>) -> F + Send + 'static,
) -> Response
where
    F: Future<Output = Option<Replies>> + Send + 'static,
{
    let pending = tasks.token();
    ws.max_message_size(REALTIME_FRAME_LIMIT)
        .max_frame_size(REALTIME_FRAME_LIMIT)
        .on_upgrade(move |mut socket| async move {
            let _pending = pending;
            if shutdown.is_cancelled() { return; }
            let (tx, rx) = mpsc::channel(8);
            let Some(mut replies) = start(rx).await else { return };
            loop {
                tokio::select! {
                    biased;
                    _ = shutdown.cancelled() => break,
                    message = socket.recv() => match message {
                        Some(Ok(Message::Text(frame))) if tx.try_send(frame.to_string()).is_ok() => {},
                        Some(Ok(Message::Ping(_) | Message::Pong(_))) => {},
                        _ => break,
                    },
                    reply = replies.recv() => {
                        let Some(Ok(bytes)) = reply else { break };
                        let Ok(text) = String::from_utf8(bytes) else { break };
                        if !matches!(timeout(Duration::from_secs(5), socket.send(Message::Text(text.into()))).await, Ok(Ok(()))) {
                            break;
                        }
                    }
                }
            }
        })
}

use crate::http::{
    error::Error,
    inference::{Calls, Credential},
    write::metadata,
};
use application::{invocations::Start, write::WriteMeta};
use axum::{
    Router,
    extract::{Query, State},
    http::HeaderMap,
    routing::get,
};
use gateway::{
    chat::Invocation,
    invoke::entry::Scope,
    media::realtime::{self, Session},
};
use serde::{Deserialize, Serialize};
use wire::native::action::{Action, Kind};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Options {
    model: String,
    seconds: Option<u32>,
}

pub fn routes<F, T>(
    calls: Calls,
    tasks: TaskTracker,
    shutdown: CancellationToken,
    start: F,
) -> Router
where
    F: Fn(Invocation, WriteMeta, String, u32, mpsc::Receiver<String>) -> T
        + Send
        + Sync
        + Clone
        + 'static,
    T: Future<Output = Option<Replies>> + Send + 'static,
{
    let connect = get(connect::<F, T>).with_state((calls, tasks, shutdown, start));
    Router::new()
        .route("/realtime", connect.clone())
        .route("/v1/realtime", connect)
}

async fn connect<F, T>(
    State((calls, tasks, shutdown, start)): State<(Calls, TaskTracker, CancellationToken, F)>,
    headers: HeaderMap,
    auth: Credential,
    ws: WebSocketUpgrade,
    Query(options): Query<Options>,
) -> Result<Response, Error>
where
    F: Fn(Invocation, WriteMeta, String, u32, mpsc::Receiver<String>) -> T
        + Send
        + Sync
        + Clone
        + 'static,
    T: Future<Output = Option<Replies>> + Send + 'static,
{
    let invocation = auth.authenticate(&calls.gate, Scope::Realtime).await?;
    match realtime::session(invocation.uses_grok_media(), options.seconds)
        .ok_or(Error::InvalidInput)?
    {
        Session::Stream => Ok(upgrade(ws, tasks, shutdown, move |audio| async move {
            let input = Action::new(Kind::Realtime, options.model, serde_json::json!({})).input();
            let request = Start {
                command: auth.command(invocation),
                input,
                fallback: None,
                diagnostics: false,
            };
            let (_, replies) = (calls.start)(request, auth.intent, Some(audio))
                .await
                .ok()?;
            Some(replies)
        })),
        Session::Metered(seconds) => {
            let meta = metadata(&headers, None, &(invocation.grant.get(), &options))?;
            Ok(upgrade(ws, tasks, shutdown, move |audio| {
                start(invocation, meta, options.model, seconds, audio)
            }))
        }
    }
}
