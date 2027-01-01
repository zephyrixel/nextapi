//! Fixed-origin media transport. Signed artifact links never receive account
//! headers or leave this boundary. Only operator-authorized origins can serve them.
use crate::oauth::{Provider, Tokens};
use inference::MediaMeasurement;
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde_json::Value;
use std::time::Duration;

pub const VIDEO_LIMIT: usize = 32 * 1024 * 1024;
pub const AUDIO_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    NotSent,
    Rejected,
    Unknown,
}
use Failure::*;
pub type Result<T> = std::result::Result<T, Failure>;

pub struct Client {
    pub(crate) provider: Provider,
    tokens: Tokens,
}
impl Client {
    pub fn new(provider: Provider, tokens: Tokens) -> Self {
        Self { provider, tokens }
    }

    pub fn request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        if !path.starts_with('/') || path.starts_with("//") || path.contains(['\\', '?', '#']) {
            return Err(NotSent);
        }
        let base = if self.provider.config.platform == crate::oauth::Platform::Grok {
            &self.provider.api
        } else {
            &self.provider.resource
        };
        let url = base.join(path).map_err(|_| NotSent)?;
        if url.origin() != base.origin() {
            return Err(NotSent);
        }
        Ok(self.authorize(self.provider.client.request(method, url)))
    }

    pub(crate) fn authorize(&self, builder: RequestBuilder) -> RequestBuilder {
        self.provider
            .headers(builder)
            .bearer_auth(&self.tokens.access_token)
            .timeout(Duration::from_secs(60))
    }

    pub async fn video(&self, status: &Value, seedance: bool) -> Result<Vec<u8>> {
        let link = if seedance {
            &status["content"]["video_url"]
        } else {
            &status["video"]["url"]
        };
        let link = link.as_str().ok_or(Unknown)?;
        let url = outbound::endpoint(link, self.provider.local).ok_or(Unknown)?;
        if url.origin() != self.provider.resource.origin()
            && !self.provider.config.artifact_origins.iter().any(|allowed| {
                outbound::endpoint(allowed, self.provider.local)
                    .is_some_and(|u| u.origin() == url.origin())
            })
        {
            return Err(Unknown);
        }
        let response = self
            .provider
            .client
            .get(url)
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(|_| Unknown)?;
        if response.status() != StatusCode::OK {
            return Err(Unknown);
        }
        // A completed download with missing duration is a metering mismatch.
        // The job owner records it for review instead of polling it again.
        read(response, VIDEO_LIMIT).await
    }
}

pub async fn send(request: RequestBuilder) -> Result<Response> {
    let response = request.send().await.map_err(|e| {
        if e.is_connect() || e.is_builder() {
            NotSent
        } else {
            Unknown
        }
    })?;
    match response.status() {
        s if s.is_success() => Ok(response),
        StatusCode::BAD_REQUEST
        | StatusCode::UNAUTHORIZED
        | StatusCode::FORBIDDEN
        | StatusCode::NOT_FOUND
        | StatusCode::UNPROCESSABLE_ENTITY
        | StatusCode::TOO_MANY_REQUESTS => Err(Rejected),
        _ => Err(Unknown),
    }
}

pub async fn read(mut response: Response, max: usize) -> Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|len| len > max as u64)
    {
        return Err(Unknown);
    }
    let mut out = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Unknown)? {
        if out.len() + chunk.len() > max {
            return Err(Unknown);
        }
        out.extend_from_slice(&chunk);
    }
    if out.is_empty() {
        return Err(Unknown);
    }
    Ok(out)
}

pub async fn json(request: RequestBuilder) -> Result<Value> {
    let bytes = read(send(request).await?, 2 * 1024 * 1024).await?;
    serde_json::from_slice(&bytes).map_err(|_| Unknown)
}

pub fn handle(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|id| {
            (1..=256).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        })
        .ok_or(Unknown)
}

// Parse ISO BMFF box boundaries, including 64-bit lengths. Never assume
// that a file signature or a successful status implies a produced video.
fn boxes(mut bytes: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let kind = bytes.get(4..8)?;
        let (end, header) = match u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) {
            0 => (bytes.len(), 8),
            1 => (
                usize::try_from(u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?)).ok()?,
                16,
            ),
            size => (size as usize, 8),
        };
        let content = bytes.get(header..end)?;
        bytes = bytes.get(end..)?;
        Some((kind, content))
    })
}
/// Preserve the movie timescale until the caller applies the quoted unit.
pub fn video_duration(bytes: &[u8]) -> Option<MediaMeasurement> {
    let mut movie = None;
    let mut payload = false;
    let mut brand = false;
    let mut parsed = 0;
    for (kind, data) in boxes(bytes) {
        parsed = data.as_ptr() as usize - bytes.as_ptr() as usize + data.len();
        match kind {
            b"ftyp" => brand = data.len() >= 8,
            b"moov" => movie = Some(data),
            b"mdat" => payload |= !data.is_empty(),
            _ => {}
        }
    }
    if !brand || !payload || parsed != bytes.len() {
        return None;
    }
    let movie = movie?;
    let is_video = boxes(movie)
        .filter(|(k, _)| *k == b"trak")
        .any(|(_, track)| {
            boxes(track).any(|(k, m)| {
                k == b"mdia" && boxes(m).any(|(t, h)| t == b"hdlr" && h.get(8..12) == Some(b"vide"))
            })
        });
    if !is_video {
        return None;
    }
    let (_, mvhd) = boxes(movie).find(|(k, _)| *k == b"mvhd")?;
    let (pos, duration) = match mvhd.first()? {
        0 => (
            12,
            u64::from(u32::from_be_bytes(mvhd.get(16..20)?.try_into().ok()?)),
        ),
        1 => (20, u64::from_be_bytes(mvhd.get(24..32)?.try_into().ok()?)),
        _ => return None,
    };
    let scale = u32::from_be_bytes(mvhd.get(pos..pos + 4)?.try_into().ok()?);
    if scale == 0 || duration == 0 {
        return None;
    }
    Some(MediaMeasurement::Elapsed {
        ticks: duration,
        ticks_per_second: u64::from(scale),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_incomplete_or_non_video_media() {
        assert!(video_duration(b"example").is_none());
        assert!(video_duration(&[0, 0, 0, 1, 0, 0, 0, 0]).is_none());
        assert!(handle(&Value::from("../example")).is_err());
    }
}

pub mod audio;
pub mod realtime;
pub mod video;
pub mod voices;
