use super::{Client, Failure, Result};
use futures_util::{SinkExt, StreamExt};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message as Frame,
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};

pub struct Realtime(WebSocketStream<reqwest::Upgraded>);

pub async fn connect(client: &Client, model: &str) -> Result<Realtime> {
    let key = generate_key();
    let response = client
        .request(Method::GET, "/v1/realtime")?
        .query(&[("model", model)])
        .version(reqwest::Version::HTTP_11)
        .header("connection", "Upgrade")
        .header("upgrade", "websocket")
        .header("sec-websocket-version", "13")
        .header("sec-websocket-key", &key)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(|_| Failure::NotSent)?;
    if response.status() != StatusCode::SWITCHING_PROTOCOLS {
        return Err(Failure::Rejected);
    }
    if response
        .headers()
        .get("sec-websocket-accept")
        .is_none_or(|s| s.as_bytes() != derive_accept_key(key.as_bytes()).as_bytes())
    {
        return Err(Failure::Unknown);
    }
    let stream = response.upgrade().await.map_err(|_| Failure::Unknown)?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(wire::media::REALTIME_FRAME_LIMIT))
        .max_frame_size(Some(wire::media::REALTIME_FRAME_LIMIT));
    Ok(Realtime(
        WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await,
    ))
}

// Accept audio-buffer control and a small explicit session shape only.
// Downstream cannot select another model, custom voice or tool endpoint.
fn input(raw: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let name = v["type"].as_str()?;
    Some(match name {
        "input_audio_buffer.append" => json!({"type":name,"audio":v["audio"].as_str()?}),
        "input_audio_buffer.commit"
        | "input_audio_buffer.clear"
        | "response.create"
        | "response.cancel" => json!({"type":name}),
        "session.update" => {
            let voice = v["session"]["voice"].as_str()?;
            if !matches!(
                voice,
                "ara" | "rex" | "sal" | "eve" | "leo" | "Ara" | "Rex" | "Sal" | "Eve" | "Leo"
            ) {
                return None;
            }
            json!({"type":name,"session":{"voice":voice}})
        }
        _ => return None,
    })
}

impl Realtime {
    pub async fn send(&mut self, frame: &str) -> Option<()> {
        let event = input(frame)?;
        self.0.send(Frame::text(event.to_string())).await.ok()
    }

    pub async fn next(&mut self) -> Option<Vec<u8>> {
        loop {
            match self.0.next().await?.ok()? {
                Frame::Text(raw) => {
                    let event: Value = serde_json::from_str(&raw).ok()?;
                    if event["type"].as_str()? == "error" {
                        return None;
                    }
                    return Some(raw.as_bytes().to_vec());
                }
                Frame::Ping(_) | Frame::Pong(_) => {}
                _ => return None,
            }
        }
    }
}
