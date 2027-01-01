//! Sequential text and function turns. The socket owns no execution rights. Every turn
//! authenticates again and claims its id in the admission transaction.
use super::*;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code};
use serde::Deserialize;
use serde_json::json;
use wire::gemini::LiveSession;

enum Session {
    Responses,
    Live(LiveSession),
}

pub async fn responses(
    State(calls): State<LiveCalls>,
    material: Credential,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    upgrade(calls, material, ws, Session::Responses).await
}

pub async fn live(
    State(calls): State<LiveCalls>,
    material: Credential,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    upgrade(calls, material, ws, Session::Live(LiveSession::default())).await
}

async fn upgrade(
    LiveCalls {
        engine,
        gate,
        tasks,
        shutdown,
    }: LiveCalls,
    material: Credential,
    ws: WebSocketUpgrade,
    mode: Session,
) -> Result<Response> {
    material.authenticate(&gate, "socket", 60).await?;
    let pending = tasks.token();
    Ok(ws
        .max_message_size(256 * 1024)
        .max_frame_size(256 * 1024)
        .on_upgrade(move |socket| async move {
            let _pending = pending;
            let _ = serve(socket, mode, engine, gate, shutdown, material).await;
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
        let invalid = || ErrorCode::InvalidInput;
        match self {
            Self::Responses => {
                let Command::Create { event_id, response } =
                    serde_json::from_str(raw).map_err(|_| invalid())?;
                let mut chat = response.into_chat().ok_or_else(invalid)?;
                chat.stream = true;
                Ok(Some((event_id, chat)))
            }
            Self::Live(session) => session.parse(raw).map_err(|error| match error {
                wire::DecodeError::EventOrder => ErrorCode::Conflict,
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
    .map_err(|_| ErrorCode::Timeout)?
    .map_err(|_| ErrorCode::Unavailable)
}

async fn serve(
    mut socket: WebSocket,
    mut mode: Session,
    engine: crate::invoke::Driver,
    gate: InvocationAccess,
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
                if let Err(error) =
                    exchange(&mut socket, &mut mode, &engine, &gate, &material, &text).await
                {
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
    engine: &crate::invoke::Driver,
    gate: &InvocationAccess,
    material: &Credential,
    raw: &str,
) -> Result<()> {
    let Some((id, chat)) = mode.parse(raw)? else {
        return send(socket, json!({"setupComplete":{}}).to_string()).await;
    };
    if id.trim().is_empty() || id.len() > 128 {
        return Err(ErrorCode::InvalidInput);
    }
    let (key, format) = match mode {
        Session::Responses => ("responses", Format::Responses),
        Session::Live(_) => ("live", Format::Live),
    };
    let mut history =
        (format == Format::Live && !chat.tools.is_empty()).then(|| chat.messages.clone());
    let mut command = material.command(material.authenticate(gate, "inference", 3000).await?);
    command.turn = Some(digest(format!("{key}/{id}")));
    let (_, mut rx) = material
        .request(engine, Input::Conversation(chat, format))
        .start(command, false, None)
        .map_err(|failure| api::http::error::Error::from(failure.code))?;
    while let Some(frame) = rx.recv().await {
        let bytes = frame.map_err(|failure| api::http::error::Error::from(failure.code))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| ErrorCode::Upstream)?;
        // The renderer owns event boundaries. A single upstream chunk may
        // produce several events, each sent as its own WebSocket message.
        for line in text.lines() {
            if let Some(data) = line.strip_prefix("data: ") {
                send(socket, data.to_owned()).await?;
                if let (Session::Live(session), Some(input)) = (&mut *mode, &mut history) {
                    session
                        .delivered(data, input)
                        .map_err(|_| ErrorCode::Upstream)?;
                }
            }
        }
    }
    Ok(())
}
