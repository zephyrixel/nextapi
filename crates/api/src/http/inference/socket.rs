//! Sequential text and function turns. The socket owns no execution rights. Every turn
//! authenticates again and claims its id in the admission transaction.
use super::Credential;
use crate::http::{error::Error, session::digest};
use axum::{Router, extract::State, response::Response, routing::get};
use gateway::invoke::delivery::DeliveryError;
use inference::chat::Chat;

use tokio::{
    sync::mpsc,
    time::{Duration, timeout},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use wire::{
    chat::{Format, ResponsesRequest},
    native::Input,
};

type Result<T> = std::result::Result<T, Error>;
pub type Frames = mpsc::Receiver<std::result::Result<Vec<u8>, DeliveryError>>;

use gateway::invoke::entry::Scope;

impl super::Calls {
    async fn authorize(&self, credential: &Credential) -> Result<()> {
        credential.authenticate(&self.gate, Scope::Socket).await?;
        Ok(())
    }
    async fn start_turn(
        &self,
        credential: &Credential,
        input: Input,
        turn: Vec<u8>,
    ) -> Result<Frames> {
        let invocation = credential
            .authenticate(&self.gate, Scope::Inference)
            .await?;
        let mut command = credential.command(invocation);
        command.turn = Some(turn);
        let start = application::invocations::Start {
            command,
            input,
            fallback: None,
            diagnostics: false,
        };
        let (_, frames) = (self.start)(start, credential.intent.clone(), None)
            .await
            .map_err(|error| Error::from(error.code))?;
        Ok(frames)
    }
}

#[derive(Clone)]
struct Calls {
    operations: super::Calls,
    tasks: TaskTracker,
    shutdown: CancellationToken,
}

pub fn routes(operations: super::Calls, tasks: TaskTracker, shutdown: CancellationToken) -> Router {
    let calls = Calls {
        operations,
        tasks,
        shutdown,
    };
    let responses = get(responses).with_state(calls.clone());
    Router::new()
        .route("/responses", responses.clone())
        .route("/v1/responses", responses.clone())
        .route("/backend-api/codex/responses", responses)
        .route(
            "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent",
            get(live).with_state(calls),
        )
}

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code};
use serde::Deserialize;
use serde_json::json;
use wire::gemini::LiveSession;

enum Session {
    Responses,
    Live(LiveSession),
}

async fn responses(
    State(calls): State<Calls>,
    material: Credential,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    upgrade(calls, material, ws, Session::Responses).await
}

async fn live(
    State(calls): State<Calls>,
    material: Credential,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    upgrade(calls, material, ws, Session::Live(LiveSession::default())).await
}

async fn upgrade(
    Calls {
        operations,
        tasks,
        shutdown,
    }: Calls,
    material: Credential,
    ws: WebSocketUpgrade,
    mode: Session,
) -> Result<Response> {
    operations.authorize(&material).await?;
    let pending = tasks.token();
    Ok(ws
        .max_message_size(256 * 1024)
        .max_frame_size(256 * 1024)
        .on_upgrade(move |socket| async move {
            let _pending = pending;
            let _ = serve(socket, mode, operations, shutdown, material).await;
        }))
}

#[derive(Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
enum Command {
    #[serde(rename = "response.create")]
    Create {
        event_id: String,
        response: ResponsesRequest,
    },
}

impl Session {
    fn parse(&mut self, raw: &str) -> Result<Option<(String, Chat)>> {
        let invalid = || Error::InvalidInput;
        match self {
            Self::Responses => {
                let Command::Create { event_id, response } =
                    serde_json::from_str(raw).map_err(|_| invalid())?;
                let mut chat = response.into_chat().ok_or_else(invalid)?;
                chat.stream = true;
                Ok(Some((event_id, chat)))
            }
            Self::Live(session) => session.parse(raw).map_err(|error| match error {
                wire::DecodeError::EventOrder => Error::Conflict,
                _ => invalid(),
            }),
        }
    }
}

async fn send(socket: &mut WebSocket, text: String) -> Result<()> {
    timeout(
        Duration::from_secs(5),
        socket.send(Message::Text(text.into())),
    )
    .await
    .map_err(|_| Error::Timeout)?
    .map_err(|_| Error::Unavailable)
}

async fn serve(
    mut socket: WebSocket,
    mut mode: Session,
    operations: super::Calls,
    shutdown: tokio_util::sync::CancellationToken,
    material: Credential,
) -> Result<()> {
    loop {
        let next = tokio::select! {
            biased;
            _ = shutdown.cancelled() => {
                let close = CloseFrame { code: close_code::AWAY, reason: "shutdown".into() };
                let _ = timeout(Duration::from_secs(2), socket.send(Message::Close(Some(close)))).await;
                break;
            }
            incoming = timeout(Duration::from_secs(90), socket.recv()) => incoming,
        };
        let Ok(Some(Ok(message))) = next else { break };
        match message {
            Message::Ping(_) | Message::Pong(_) => continue,
            Message::Text(text) => {
                // Dropping the receiver stops delivery, never the driver's settlement.
                let result = tokio::select! {
                    biased;
                    _ = shutdown.cancelled() => continue,
                    result = exchange(&mut socket, &mut mode, &operations, &material, &text) => result,
                };
                if let Err(error) = result {
                    send(
                        &mut socket,
                        json!({"type":"error","error":{"code":error}}).to_string(),
                    )
                    .await?;
                }
            }
            _ => break,
        }
    }
    Ok(())
}

async fn exchange(
    socket: &mut WebSocket,
    mode: &mut Session,
    operations: &super::Calls,
    material: &Credential,
    raw: &str,
) -> Result<()> {
    let Some((id, chat)) = mode.parse(raw)? else {
        return send(socket, json!({"setupComplete":{}}).to_string()).await;
    };
    if id.trim().is_empty() || id.len() > 128 {
        return Err(Error::InvalidInput);
    }
    let (key, format) = match mode {
        Session::Responses => ("responses", Format::Responses),
        Session::Live(_) => ("live", Format::Live),
    };
    let mut history =
        (format == Format::Live && !chat.tools.is_empty()).then(|| chat.messages.clone());
    let mut rx = operations
        .start_turn(
            material,
            Input::Conversation(chat, format),
            digest(format!("{key}/{id}")),
        )
        .await?;
    while let Some(frame) = rx.recv().await {
        let bytes = frame.map_err(|failure| Error::from(failure.code))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| Error::Upstream)?;
        // The renderer owns event boundaries. A single upstream chunk may
        // produce several events, each sent as its own WebSocket message.
        for line in text.lines() {
            if let Some(data) = line.strip_prefix("data: ") {
                send(socket, data.to_owned()).await?;
                if let (Session::Live(session), Some(input)) = (&mut *mode, &mut history) {
                    session
                        .delivered(data, input)
                        .map_err(|_| Error::Upstream)?;
                }
            }
        }
    }
    Ok(())
}
