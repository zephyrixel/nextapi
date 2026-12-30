//! Voice and video keep the selected HTTP client's DNS, proxy and TLS policy.
//! A queued video or an empty audio stream is never a completed product.
use crate::{
    connector::{Failure, Request, status},
    oauth::{Provider, Tokens},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use reqwest::{Response, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};
use wire::native::action::{Action, Kind};

async fn read(mut response: Response, media: &str, limit: usize) -> Result<Vec<u8>, Failure> {
    if response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        != Some(media)
    {
        return Err(Failure::Invalid);
    }
    let mut out = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Invalid)? {
        if chunk.len() > limit - out.len() {
            return Err(Failure::Invalid);
        }
        out.extend_from_slice(&chunk);
    }
    if out.is_empty() {
        return Err(Failure::Invalid);
    }
    Ok(out)
}
fn milliseconds(seconds: &Value) -> Option<u32> {
    let value = (seconds.as_f64()? * 1000.).ceil();
    (1.0..=600000.).contains(&value).then_some(value as u32)
}

impl Provider {
    pub async fn media(
        &self,
        tokens: &Tokens,
        request: &Request,
        a: &Action,
    ) -> Result<(Vec<u8>, u32), Failure> {
        let path = match a.kind {
            Kind::Tts => "/v1/tts",
            Kind::Stt => "/v1/stt",
            Kind::Video => "/v1/videos/generations",
            _ => return Err(Failure::NotSent),
        };
        let url = self.api.join(path).map_err(|_| Failure::NotSent)?;
        let builder = self
            .client
            .post(url)
            .bearer_auth(&tokens.access_token)
            .timeout(Duration::from_secs(105));
        let builder = if a.kind == Kind::Stt {
            let data = a.file.as_ref().ok_or(Failure::NotSent)?;
            let mut form = reqwest::multipart::Form::new().part(
                "file",
                reqwest::multipart::Part::bytes(data.clone()).file_name("audio"),
            );
            if let Some(language) = a.body["language"].as_str() {
                form = form.text("language", language.to_owned())
            }
            builder.multipart(form)
        } else {
            builder
                .header("content-type", "application/json")
                .body(request.body.clone())
        };
        let response = builder.send().await.map_err(|e| {
            if e.is_connect() || e.is_builder() {
                Failure::NotSent
            } else {
                Failure::Invalid
            }
        })?;
        if response.status() != StatusCode::ACCEPTED || a.kind != Kind::Video {
            status(&response)?
        }
        if a.kind == Kind::Tts {
            let bytes = read(response, "audio/mpeg", 8 * 1024 * 1024).await?;
            if !bytes.starts_with(b"ID3")
                && !bytes
                    .get(..2)
                    .is_some_and(|b| b[0] == 0xff && b[1] & 0xe0 == 0xe0)
            {
                return Err(Failure::Invalid);
            }
            return Ok((bytes, a.bound(0).ok_or(Failure::Invalid)?));
        }
        let bytes = read(response, "application/json", 1024 * 1024).await?;
        let mut doc: Value = serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?;
        if doc.get("error").is_some_and(|v| !v.is_null()) {
            return Err(Failure::Invalid);
        }
        if a.kind == Kind::Stt {
            let duration = [
                &doc["duration"],
                &doc["duration_seconds"],
                &doc["usage"]["seconds"],
            ]
            .into_iter()
            .find_map(milliseconds)
            .ok_or(Failure::Invalid)?;
            if !doc["text"].is_string() {
                return Err(Failure::Invalid);
            }
            return Ok((bytes, duration));
        }
        if let Some(id) = doc["request_id"].as_str() {
            if id.is_empty()
                || id.len() > 256
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            {
                return Err(Failure::Invalid);
            }
            let poll = self
                .api
                .join(&format!("/v1/videos/{id}"))
                .map_err(|_| Failure::Invalid)?;
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                // Submission has already succeeded. Poll failures cannot prove rejection.
                let res = self
                    .client
                    .get(poll.clone())
                    .bearer_auth(&tokens.access_token)
                    .send()
                    .await
                    .map_err(|_| Failure::Invalid)?;
                if !res.status().is_success() {
                    return Err(Failure::Invalid);
                }
                doc = serde_json::from_slice(&read(res, "application/json", 1024 * 1024).await?)
                    .map_err(|_| Failure::Invalid)?;
                match doc["status"].as_str() {
                    Some("pending" | "processing" | "queued") => continue,
                    Some("done" | "completed") => break,
                    Some("failed" | "cancelled" | "canceled" | "expired") => {
                        return Err(Failure::JobFailed);
                    }
                    _ => return Err(Failure::Invalid),
                }
            }
        }
        let video = &doc["video"];
        let url = url::Url::parse(video["url"].as_str().ok_or(Failure::Invalid)?)
            .map_err(|_| Failure::Invalid)?;
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || video["respect_moderation"] == false
        {
            return Err(Failure::Invalid);
        }
        let duration = milliseconds(&video["duration"]).ok_or(Failure::Invalid)?;
        Ok((
            json!({"model":a.model,"video":{"duration":video["duration"],"url":url.as_str()}})
                .to_string()
                .into_bytes(),
            duration,
        ))
    }

    pub async fn realtime(&self, tokens: &Tokens, model: &str) -> Result<Voice, Failure> {
        let mut url = self
            .api
            .join("/v1/realtime")
            .map_err(|_| Failure::NotSent)?;
        url.query_pairs_mut().append_pair("model", model);
        let key = generate_key();
        let response = self
            .client
            .get(url)
            .version(reqwest::Version::HTTP_11)
            .bearer_auth(&tokens.access_token)
            .header("upgrade", "websocket")
            .header("connection", "Upgrade")
            .header("sec-websocket-key", &key)
            .header("sec-websocket-version", "13")
            .send()
            .await
            .map_err(|_| Failure::NotSent)?;
        if response.status() != StatusCode::SWITCHING_PROTOCOLS {
            status(&response)?;
            return Err(Failure::Invalid);
        }
        if response
            .headers()
            .get("sec-websocket-accept")
            .and_then(|v| v.to_str().ok())
            != Some(derive_accept_key(key.as_bytes()).as_str())
            || response
                .headers()
                .get("upgrade")
                .is_none_or(|h| !h.as_bytes().eq_ignore_ascii_case(b"websocket"))
            || response.headers().contains_key("sec-websocket-extensions")
        {
            return Err(Failure::Invalid);
        }
        let stream = response.upgrade().await.map_err(|_| Failure::Invalid)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(256 * 1024))
            .max_frame_size(Some(256 * 1024));
        Ok(Voice {
            socket: WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await,
            bytes: 0,
        })
    }
}

pub struct Voice {
    socket: WebSocketStream<reqwest::Upgraded>,
    bytes: u32,
}
fn pcm(value: &Value) -> Result<u32, Failure> {
    let bytes = STANDARD
        .decode(value.as_str().ok_or(Failure::Invalid)?)
        .map_err(|_| Failure::Invalid)?;
    if bytes.is_empty() || !bytes.len().is_multiple_of(2) {
        return Err(Failure::Invalid);
    }
    u32::try_from(bytes.len()).map_err(|_| Failure::Invalid)
}
impl Voice {
    fn measure(&mut self, value: &Value) -> Result<(), Failure> {
        self.bytes = self
            .bytes
            .checked_add(pcm(value)?)
            .filter(|n| *n <= 120000 * 48)
            .ok_or(Failure::Invalid)?;
        Ok(())
    }
    pub async fn send(&mut self, frame: String) -> Result<(), Failure> {
        let value: Value = serde_json::from_str(&frame).map_err(|_| Failure::Invalid)?;
        match value["type"].as_str() {
            Some("input_audio_buffer.append") => self.measure(&value["audio"])?,
            Some("input_audio_buffer.commit" | "input_audio_buffer.clear") => {}
            Some("response.create") if value.get("response").is_none() => {}
            Some("session.update") => {
                let s = value["session"].as_object().ok_or(Failure::Invalid)?;
                if !s
                    .keys()
                    .all(|k| matches!(k.as_str(), "voice" | "instructions" | "turn_detection"))
                {
                    return Err(Failure::Invalid);
                }
            }
            _ => return Err(Failure::Invalid),
        }
        self.socket
            .send(Message::Text(frame.into()))
            .await
            .map_err(|_| Failure::Invalid)
    }
    pub async fn next(&mut self) -> Result<(Vec<u8>, Option<u32>), Failure> {
        loop {
            let frame = self
                .socket
                .next()
                .await
                .ok_or(Failure::Invalid)?
                .map_err(|_| Failure::Invalid)?;
            let text = match frame {
                Message::Text(text) => text,
                Message::Ping(_) | Message::Pong(_) => continue,
                _ => return Err(Failure::Invalid),
            };
            let doc: Value = serde_json::from_str(&text).map_err(|_| Failure::Invalid)?;
            let mut terminal = None;
            match doc["type"].as_str().ok_or(Failure::Invalid)? {
                "error" => return Err(Failure::Invalid),
                "response.audio.delta" | "response.output_audio.delta" => {
                    self.measure(&doc["delta"])?
                }
                "response.done" => {
                    if self.bytes == 0 || doc["response"]["status"] != "completed" {
                        return Err(Failure::Invalid);
                    }
                    // Default 24 kHz, signed mono PCM16. Round the combined byte count once.
                    terminal = Some(self.bytes.div_ceil(48))
                }
                _ => {}
            }
            return Ok((text.as_bytes().to_vec(), terminal));
        }
    }
}
