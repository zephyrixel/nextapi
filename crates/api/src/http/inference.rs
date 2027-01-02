mod entry;
mod history;
mod models;
mod objects;
mod search;
pub mod socket;
use crate::http::{response::tagged, write::id};
use ::inference::chat::Chat;
use application::{
    invocations::{self, Start},
    write::Failure,
};
use axum::{
    Router,
    extract::{Path, Query, State},
    http::StatusCode,
};
pub use entry::{Access, Calls};
use gateway::{chat, invoke::entry::Scope};
use wire::{
    chat::{Format, MessagesRequest, ResponsesRequest},
    native::Input,
};
type Result<T, E = Error> = std::result::Result<T, E>;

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

/// Protocol prefixes and aliases share a single set of bound operations.
use super::Operation;
use gateway::invoke::entry::Source;
pub type Directory =
    Operation<(chat::Invocation, gateway::discovery::Query), Vec<gateway::discovery::Entry>>;
pub type GrantUsage = Operation<Source, invocations::Usage>;
pub type Caches = Operation<(chat::Invocation, Option<i64>, i64), Vec<invocations::Cached>>;

pub fn routes<I: application::images::Generate, V: application::video::Generate>(
    calls: Calls,
    directory: Directory,
    usage_report: GrantUsage,
    caches: Caches,
    images: I,
    video: V,
) -> Router {
    use axum::routing::{get, post};
    let discovery = (calls.gate.clone(), directory);
    let models = get(models::list).with_state(discovery.clone());
    let model = get(models::get).with_state(discovery);
    let generate = model
        .clone()
        .merge(post(models::generate).with_state(calls.clone()));
    let search = post(search::search).with_state(calls.clone());
    let message_tokens = post(models::count).with_state(calls.clone());
    let messages = post(messages).with_state(calls.clone());
    let usage = get(usage).with_state(usage_report);
    let responses = Router::new()
        .route(
            "/alpha/search",
            post(search::alpha).with_state(calls.clone()),
        )
        .route(
            "/responses/compact",
            post(history::compact).with_state(calls.clone()),
        )
        .route("/models", models.clone())
        .route("/models/{model}", model)
        .route(
            "/responses",
            post(responses::<I, V>).with_state((calls.clone(), images, video)),
        );
    let openai = responses
        .clone()
        .route("/web_search", search.clone())
        .route("/x_search", search)
        .route("/chat/completions", post(infer).with_state(calls.clone()));
    Router::new()
        .nest("/backend-api/codex", responses)
        .nest("/v1", openai.clone())
        .merge(openai)
        .route(
            "/v1/responses/input_tokens",
            post(models::response_tokens).with_state(calls.clone()),
        )
        .route("/v1/messages/count_tokens", message_tokens.clone())
        .route("/v1/messages", messages.clone())
        .route(
            "/v1/embeddings",
            post(models::embed).with_state(calls.clone()),
        )
        .route("/v1beta/models", models.clone())
        .route("/v1beta/models/{model}", generate.clone())
        .route("/v1/usage", usage.clone())
        .route("/antigravity/models", models.clone())
        .route("/antigravity/v1/models", models.clone())
        .route("/antigravity/v1/usage", usage)
        .route("/antigravity/v1/messages", messages)
        .route("/antigravity/v1/messages/count_tokens", message_tokens)
        .route("/antigravity/v1beta/models", models)
        .route("/antigravity/v1beta/models/{model}", generate)
        .route("/v1/systemone", post(system_one).with_state(calls.clone()))
        .route(
            "/v1beta/interactions",
            post(objects::interact).with_state(calls.clone()),
        )
        .route(
            "/v1beta/cachedContents",
            post(objects::create)
                .with_state(calls.clone())
                .merge(get(objects::list).with_state((calls.gate.clone(), caches))),
        )
        .route(
            "/v1beta/cachedContents/{id}",
            get(objects::read)
                .patch(objects::update)
                .delete(objects::read)
                .with_state(calls),
        )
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

async fn responses<I: application::images::Generate, V: application::video::Generate>(
    State((calls, images, video)): State<(Calls, I, V)>,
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
        ResponseInput::Image(image) => {
            return super::media::images::generate(
                &images,
                &calls.gate,
                headers,
                material,
                image.generation(),
                true,
            )
            .await;
        }
        ResponseInput::Video(read) => {
            return super::media::video::understand(&video, &calls.gate, &headers, material, read)
                .await;
        }
    };
    run(calls, headers, material, input).await
}

pub(super) async fn system_one(
    State(calls): State<Calls>,
    material: Credential,
    headers: HeaderMap,
    Json(request): Json<wire::native::system_one::Request>,
) -> Result<Response> {
    let input = request.input().ok_or(Error::InvalidInput)?;
    run(calls, headers, material, input).await
}

pub(super) async fn infer(
    State(calls): State<Calls>,
    headers: HeaderMap,
    material: Credential,
    Json(input): Json<Chat>,
) -> Result<Response> {
    run(
        calls,
        headers,
        material,
        Input::Conversation(input, Format::Chat),
    )
    .await
}

pub(super) async fn messages(
    State(calls): State<Calls>,
    headers: HeaderMap,
    material: Credential,
    Json(input): Json<MessagesRequest>,
) -> Result<Response> {
    run(
        calls,
        headers,
        material,
        Input::Conversation(
            input.into_chat().ok_or(Error::InvalidInput)?,
            Format::Messages,
        ),
    )
    .await
}

async fn run(
    calls: Calls,
    headers: HeaderMap,
    material: Credential,
    input: Input,
) -> Result<Response> {
    let invocation = material.authenticate(&calls.gate, Scope::Inference).await?;
    let mut alternate = headers.get_all("x-nextapi-fallback-key").iter();
    let fallback = if let Some(value) = alternate.next() {
        if alternate.next().is_some() {
            return Err(Error::InvalidInput);
        }
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", value.clone());
        Some(
            grant_digest(&headers)
                .map(|digest| material.source(digest))
                .map_err(|_| Failure::Authentication),
        )
    } else {
        None
    };
    respond(calls, headers, material, invocation, input, fallback).await
}

pub(super) async fn respond(
    calls: Calls,
    headers: HeaderMap,
    material: Credential,
    invocation: chat::Invocation,
    input: Input,
    fallback: Option<std::result::Result<gateway::invoke::entry::Source, Failure>>,
) -> Result<Response> {
    let stream = input.stream();
    let speech = matches!(&input,Input::Action(a) if a.kind==wire::native::action::Kind::Tts);
    let start = Start {
        command: material.command(invocation),
        input,
        fallback,
        diagnostics: headers.contains_key("x-nextapi-timing"),
    };
    Ok(match (calls.start)(start, material.intent, None).await {
        Ok((id, rx)) => deliver(id, rx, stream, speech).await,
        Err(failure) => super::error::delivery_response(failure),
    })
}
async fn usage(
    State(report): State<GrantUsage>,
    material: Credential,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Result<Json<serde_json::Value>> {
    use serde_json::json;

    if query.is_some() {
        return Err(Error::InvalidInput);
    }
    let (usage, tariff, factor) = report(material.source(material.digest.clone())).await?;
    let rates: Vec<_> = usage
        .rates
        .into_iter()
        .map(
            |(model, dimension, unit, denominator, output, cached, basis)| {
                json!({
                    "model":model,"dimension":dimension,"unit_price":unit,"denominator":denominator,
                    "output_unit_price":output,"cached_input_unit_price":cached,"basis":basis
                })
            },
        )
        .collect();
    let limits: Vec<_> = usage
        .limits
        .into_iter()
        .map(|(period, ceiling, used, held, remaining, ends_at)| {
            json!({
                "period": period, "ceiling": ceiling, "used": used, "held": held,
                "remaining": remaining, "ends_at": ends_at
            })
        })
        .collect();
    Ok(Json(json!({
        "as_of": usage.as_of, "since": usage.since, "currency": "USD",
        "settled_calls": usage.calls, "amount": usage.amount, "limits": limits,
        "rates": rates, "price_factor": usage.price_factor, "group_rpm": usage.rpm,
        "timezone": "UTC", "tariff": crate::http::control::tariffs::UsageTariff::new(tariff, factor)
    })))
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
