use axum::{
    Json,
    body::Body,
    http::{HeaderMap, HeaderName},
    response::{IntoResponse, Response},
};
use inference::intent::{Intent, MESSAGES_VERSION, Version};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_stream::{StreamExt, wrappers::ReceiverStream};

use super::{error::Error, session::digest};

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

pub async fn deliver(
    id: i64,
    mut rx: mpsc::Receiver<Result<Vec<u8>, gateway::invoke::delivery::DeliveryError>>,
    stream: bool,
    speech: bool,
) -> Response {
    let mut response = match rx.recv().await {
        None => Error::Unavailable.into_response(),
        Some(Err(failure)) => super::error::delivery_response(failure),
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

/// Bound inference methods. Protocol prefixes and aliases are defined here.
pub struct Endpoints {
    pub alpha_search: axum::routing::MethodRouter,
    pub compact: axum::routing::MethodRouter,
    pub models: axum::routing::MethodRouter,
    pub model: axum::routing::MethodRouter,
    pub responses: axum::routing::MethodRouter,
    pub search: axum::routing::MethodRouter,
    pub chat: axum::routing::MethodRouter,
    pub live: axum::routing::MethodRouter,
    pub response_tokens: axum::routing::MethodRouter,
    pub message_tokens: axum::routing::MethodRouter,
    pub messages: axum::routing::MethodRouter,
    pub embeddings: axum::routing::MethodRouter,
    pub generate: axum::routing::MethodRouter,
    pub usage: axum::routing::MethodRouter,
    pub system_one: axum::routing::MethodRouter,
    pub interactions: axum::routing::MethodRouter,
    pub caches: axum::routing::MethodRouter,
    pub cache: axum::routing::MethodRouter,
}

impl Endpoints {
    pub fn routes(self) -> axum::Router {
        use axum::Router;
        let responses = Router::new()
            .route("/alpha/search", self.alpha_search)
            .route("/responses/compact", self.compact)
            .route("/models", self.models.clone())
            .route("/models/{model}", self.model)
            .route("/responses", self.responses);
        let openai = responses
            .clone()
            .route("/web_search", self.search.clone())
            .route("/x_search", self.search)
            .route("/chat/completions", self.chat);
        Router::new()
            .nest("/backend-api/codex", responses)
            .nest("/v1", openai.clone())
            .merge(openai)
            .route(
                "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent",
                self.live,
            )
            .route("/v1/responses/input_tokens", self.response_tokens)
            .route("/v1/messages/count_tokens", self.message_tokens.clone())
            .route("/v1/messages", self.messages.clone())
            .route("/v1/embeddings", self.embeddings)
            .route("/v1beta/models", self.models.clone())
            .route("/v1beta/models/{model}", self.generate.clone())
            .route("/v1/usage", self.usage.clone())
            .route("/antigravity/models", self.models.clone())
            .route("/antigravity/v1/models", self.models.clone())
            .route("/antigravity/v1/usage", self.usage)
            .route("/antigravity/v1/messages", self.messages)
            .route("/antigravity/v1/messages/count_tokens", self.message_tokens)
            .route("/antigravity/v1beta/models", self.models)
            .route("/antigravity/v1beta/models/{model}", self.generate)
            .route("/v1/systemone", self.system_one)
            .route("/v1beta/interactions", self.interactions)
            .route("/v1beta/cachedContents", self.caches)
            .route("/v1beta/cachedContents/{id}", self.cache)
    }
}

/// Carries the verified transport source across upgrades. A socket stores
/// neither a grant id nor a decision that could outlive a policy change.
pub struct Credential {
    pub intent: Intent,
    pub dedicated: bool,
    pub digest: Vec<u8>,
    pub source: std::net::IpAddr,
    previous: Option<core_types::CallId>,
    affinity: Option<Vec<u8>>,
}

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Credential {
    type Rejection = Error;
    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &S,
    ) -> Result<Self, Error> {
        let source = parts
            .extensions
            .get::<std::net::IpAddr>()
            .copied()
            .ok_or(Error::Forbidden)?;
        if ["x-nextapi-previous-call", "x-nextapi-affinity"]
            .iter()
            .any(|name| parts.headers.get_all(*name).iter().count() > 1)
        {
            return Err(Error::InvalidInput);
        }
        let previous = parts
            .headers
            .get("x-nextapi-previous-call")
            .map(|v| {
                super::write::id(v.to_str().map_err(|_| Error::InvalidInput)?)?
                    .try_into()
                    .map_err(|_| Error::InvalidInput)
            })
            .transpose()?;
        let grant = grant_digest(&parts.headers)?;
        let affinity = parts
            .headers
            .get("x-nextapi-affinity")
            .map(|v| {
                if !(1..=128).contains(&v.as_bytes().len()) {
                    return Err(Error::InvalidInput);
                }
                Ok(digest([grant.as_slice(), v.as_bytes()].concat()))
            })
            .transpose()?;
        Ok(Self {
            intent: parts
                .extensions
                .get::<Intent>()
                .cloned()
                .unwrap_or_default(),
            dedicated: parts.uri.path().starts_with("/antigravity/"),
            digest: grant,
            previous,
            affinity,
            source,
        })
    }
}

pub fn grant_digest(headers: &HeaderMap) -> Result<Vec<u8>, Error> {
    let mut bearer = headers.get_all("authorization").iter();
    let mut keys = headers
        .get_all("x-api-key")
        .iter()
        .chain(headers.get_all("x-goog-api-key"));
    let value = match (bearer.next(), keys.next()) {
        (Some(auth), None) if bearer.next().is_none() => auth
            .to_str()
            .ok()
            .and_then(|v| v.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
            .map(|(_, v)| v),
        (None, Some(key)) if keys.next().is_none() => key.to_str().ok(),
        _ => None,
    }
    .filter(|s| !s.is_empty() && s.len() <= 256 && !s.contains([',', ' ']))
    .ok_or(Error::Unauthenticated)?;
    Ok(digest(value))
}

impl Credential {
    pub fn command(&self, invocation: gateway::chat::Invocation) -> gateway::Invoke {
        gateway::Invoke {
            invocation,
            previous: self.previous,
            affinity: self.affinity.clone(),
            turn: None,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
pub enum ResponseInput {
    Conversation(wire::chat::ResponsesRequest),
    Image(super::media::images::ImageTool),
    Search(wire::native::search::Native),
    Video(super::media::video::Read),
}

pub trait ResponseOperations: Clone + Send + Sync + 'static {
    fn conversation(
        &self,
        headers: HeaderMap,
        material: Credential,
        input: wire::native::Input,
    ) -> impl Future<Output = Response> + Send;
    fn image(
        &self,
        headers: HeaderMap,
        material: Credential,
        input: super::media::images::ImageTool,
    ) -> impl Future<Output = Response> + Send;
    fn video(
        &self,
        headers: HeaderMap,
        material: Credential,
        input: super::media::video::Read,
    ) -> impl Future<Output = Response> + Send;
}

pub async fn responses<S: ResponseOperations>(
    axum::extract::State(operations): axum::extract::State<S>,
    headers: HeaderMap,
    material: Credential,
    Json(input): Json<ResponseInput>,
) -> Result<Response, Error> {
    use wire::{chat::Format, native::Input};
    let input = match input {
        ResponseInput::Conversation(chat) => Input::Conversation(
            chat.into_chat().ok_or(Error::InvalidInput)?,
            Format::Responses,
        ),
        ResponseInput::Search(search) => search.input().ok_or(Error::Unsatisfied)?,
        ResponseInput::Image(image) => return Ok(operations.image(headers, material, image).await),
        ResponseInput::Video(video) => return Ok(operations.video(headers, material, video).await),
    };
    Ok(operations.conversation(headers, material, input).await)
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
