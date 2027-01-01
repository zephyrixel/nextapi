use axum::{
    extract::ws::{Message, WebSocketUpgrade},
    response::Response,
};
use gateway::invoke::delivery::DeliveryError;
use std::{future::Future, time::Duration};
use tokio::{sync::mpsc, time::timeout};
use tokio_util::task::TaskTracker;
use wire::media::REALTIME_FRAME_LIMIT;

type Replies = mpsc::Receiver<Result<Vec<u8>, DeliveryError>>;

pub fn upgrade<F>(
    ws: WebSocketUpgrade,
    tasks: TaskTracker,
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
            let (tx, rx) = mpsc::channel(8);
            let Some(mut replies) = start(rx).await else { return };
            loop {
                tokio::select! {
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
