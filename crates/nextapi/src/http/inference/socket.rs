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
    State(app): State<Services>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    upgrade(app, headers, ws, Session::Responses).await
}

pub async fn live(
    State(app): State<Services>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    upgrade(app, headers, ws, Session::Live(LiveSession::default())).await
}

async fn upgrade(
    app: Services,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    mode: Session,
) -> Result<Response> {
    if headers
        .get("origin")
        .is_some_and(|v| v.as_bytes() != app.origin.as_bytes())
    {
        return Err(ErrorCode::Forbidden);
    }
    let material = grant_digest(&headers)?;
    app.store.authenticate(&material).await?;
    let pending = app.tasks.token();
    Ok(ws
        .max_message_size(256 * 1024)
        .max_frame_size(256 * 1024)
        .on_upgrade(move |socket| async move {
            let _pending = pending;
            let _ = serve(socket, mode, app, material).await;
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
    app: Services,
    material: Vec<u8>,
) -> Result<()> {
    loop {
        let next = tokio::select! {
            biased;
            _ = app.shutdown.cancelled() => {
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
                if let Err(error) = exchange(&mut socket, &mut mode, &app, &material, &text).await {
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
    app: &Services,
    material: &[u8],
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
    let (_, mut rx) = invoke(
        app,
        material,
        chat,
        format,
        false,
        Some(digest(format!("{key}/{id}"))),
    )
    .await?;
    while let Some(frame) = rx.recv().await {
        let bytes = frame.map_err(|failure| failure.code)?;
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
