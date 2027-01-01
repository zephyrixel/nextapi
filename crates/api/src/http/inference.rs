use axum::{
    body::Body,
    http::{HeaderMap, HeaderName},
    response::{IntoResponse, Response},
};
use inference::intent::{Intent, MESSAGES_VERSION, Version};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_stream::{StreamExt, wrappers::ReceiverStream};

use super::error::Error;

pub fn read_intent(headers: &HeaderMap, path: &str, socket: bool) -> Result<Intent, Error> {
    use Error::{InvalidInput as Invalid, Unsatisfied as Capability};
    let mut hop = Vec::new();
    for line in headers.get_all("connection") {
        for value in line.to_str().map_err(|_| Invalid)?.split(',') {
            if hop.len() >= 32 {
                return Err(Invalid);
            }
            hop.push(HeaderName::from_bytes(value.trim().as_bytes()).map_err(|_| Invalid)?);
        }
    }
    let values = |key: &'static str| {
        let end_to_end = !hop.iter().any(|h| h == key);
        headers.get_all(key).iter().filter(move |_| end_to_end)
    };
    let single = |key| {
        let mut lines = values(key);
        let value = lines.next();
        if lines.next().is_some() {
            return Err(Invalid);
        }
        value.map(|v| v.to_str().map_err(|_| Invalid)).transpose()
    };
    let mut intent = Intent {
        socket,
        ..Intent::default()
    };
    if let Some(version) = single("anthropic-version")? {
        if version != MESSAGES_VERSION
            || !matches!(
                path.strip_prefix("/antigravity").unwrap_or(path),
                "/v1/messages" | "/v1/messages/count_tokens"
            )
        {
            return Err(Capability);
        }
        intent.version = Some(Version::Messages);
    }
    let mut count = 0;
    for (key, version, path_allowed) in [
        (
            "anthropic-beta",
            Version::Messages,
            matches!(path, "/v1/messages" | "/v1/messages/count_tokens"),
        ),
        (
            "openai-beta",
            Version::OpenAi,
            path.ends_with("/chat/completions")
                || path.ends_with("/responses")
                || path.ends_with("/responses/input_tokens")
                || path.ends_with("/responses/compact"),
        ),
    ] {
        for line in values(key) {
            if !path_allowed || intent.version.is_some_and(|v| v != version) {
                return Err(Capability);
            }
            intent.version = Some(version);
            if !wire::adaptation::decode_beta_tokens(
                line.to_str().map_err(|_| Invalid)?,
                &mut count,
                &mut intent.betas,
            ) {
                return Err(Invalid);
            }
        }
    }
    for key in ["session_id", "x-session-id", "x-claude-code-session-id"] {
        if let Some(value) = single(key)? {
            if !(1..=128).contains(&value.len())
                || !value.bytes().all(|b| b.is_ascii_graphic() && b != b',')
            {
                return Err(Invalid);
            }
            let digest = Sha256::digest(value.as_bytes()).into();
            if intent
                .session
                .replace(digest)
                .is_some_and(|old| old != digest)
            {
                return Err(Invalid);
            }
        }
    }
    Ok(intent)
}

pub async fn deliver<E: Send + 'static>(
    id: i64,
    mut rx: mpsc::Receiver<Result<Vec<u8>, E>>,
    stream: bool,
    speech: bool,
    error: impl FnOnce(E) -> Response,
) -> Response {
    let mut response = match rx.recv().await {
        None => Error::Unavailable.into_response(),
        Some(Err(failure)) => error(failure),
        Some(Ok(first)) => {
            let (media, body) = if stream {
                let chunks = tokio_stream::once(Ok(first))
                    .chain(ReceiverStream::new(rx))
                    .map(|item| item.map_err(|_| std::io::Error::other("incomplete response")));
                ("text/event-stream", Body::from_stream(chunks))
            } else {
                (
                    if speech {
                        "audio/mpeg"
                    } else {
                        "application/json"
                    },
                    Body::from(first),
                )
            };
            ([("content-type", media), ("x-accel-buffering", "no")], body).into_response()
        }
    };
    response.headers_mut().insert("x-call-id", id.into());
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_end_to_end_headers_only() {
        let mut headers = HeaderMap::new();
        let read = |h: &HeaderMap| read_intent(h, "/v1/messages", false);
        headers.append("Anthropic-Beta", "tools, history".parse().unwrap());
        headers.append("anthropic-beta", "tools".parse().unwrap());
        assert_eq!(read(&headers).unwrap().betas.len(), 2);
        headers.insert("Connection", "keep-alive, ANTHROPIC-beta".parse().unwrap());
        assert!(!read(&headers).unwrap().requires_beta());
        headers.remove("connection");
        headers.append("anthropic-beta", "tools,,history".parse().unwrap());
        assert!(matches!(read(&headers), Err(Error::InvalidInput)));
        headers.clear();
        headers.append("Anthropic-Version", MESSAGES_VERSION.parse().unwrap());
        assert!(read_intent(&headers, "/v1/chat/completions", false).is_err());
        headers.append("anthropic-version", MESSAGES_VERSION.parse().unwrap());
        assert!(read(&headers).is_err());
    }
}
