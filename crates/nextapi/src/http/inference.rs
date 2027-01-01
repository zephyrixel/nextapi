pub(super) mod grok;
pub(super) mod history;
pub(super) mod models;
pub(super) mod objects;
pub(super) mod search;
pub(super) mod socket;

use super::{common::*, dto::ErrorCode};
use crate::invoke::{DeliveryError, Request};
use ::inference::chat::Chat;
use axum::body::Body;
use gateway::{Invoke, chat};
use providers::adaptation::{AdaptationError, Intent};
use tokio::{
    sync::mpsc,
    time::{Duration, timeout},
};
use tokio_stream::{StreamExt, wrappers::ReceiverStream};
use wire::chat::{Format, MessagesRequest, ResponsesRequest};
use wire::native::Input;

crate::substate! {
    LiveCalls {
        engine: crate::invoke::Inference,
        gate: InvocationAccess,
        tasks: tokio_util::task::TaskTracker,
        shutdown: tokio_util::sync::CancellationToken,
    }
}

crate::substate! {
    InvocationAccess {
        admission: storage::PgAdmission,
        waiting: std::sync::Arc<storage::RedisWaitRoom>,
    }
}
pub(crate) fn adaptation_error(error: AdaptationError) -> ErrorCode {
    match error {
        AdaptationError::Invalid | AdaptationError::ToolCollision => ErrorCode::InvalidInput,
        AdaptationError::Capability => ErrorCode::Unsatisfied,
        AdaptationError::Binding => ErrorCode::Unavailable,
    }
}

impl IntoResponse for DeliveryError {
    fn into_response(self) -> Response {
        self.code.response(self.retry_after)
    }
}

/// Carries the verified transport source across upgrades. A socket stores
/// neither a grant id nor a decision that could outlive a policy change.
pub(super) struct Credential {
    intent: Intent,
    dedicated: bool,
    digest: Vec<u8>,
    source: std::net::IpAddr,
    previous: Option<core_types::CallId>,
    affinity: Option<Vec<u8>>,
}

impl axum::extract::FromRequestParts<Services> for Credential {
    type Rejection = ErrorCode;
    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &Services,
    ) -> Result<Self> {
        let source = parts
            .extensions
            .get::<std::net::IpAddr>()
            .copied()
            .ok_or(ErrorCode::Forbidden)?;
        if ["x-nextapi-previous-call", "x-nextapi-affinity"]
            .iter()
            .any(|name| parts.headers.get_all(*name).iter().count() > 1)
        {
            return Err(ErrorCode::InvalidInput);
        }
        let previous = parts
            .headers
            .get("x-nextapi-previous-call")
            .map(|v| typed_id(v.to_str().map_err(|_| ErrorCode::InvalidInput)?))
            .transpose()?;
        let grant = grant_digest(&parts.headers)?;
        let affinity = parts
            .headers
            .get("x-nextapi-affinity")
            .map(|v| {
                if !(1..=128).contains(&v.as_bytes().len()) {
                    return Err(ErrorCode::InvalidInput);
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

impl Credential {
    fn command(&self, invocation: chat::Invocation) -> Invoke {
        Invoke {
            invocation,
            previous: self.previous,
            affinity: self.affinity.clone(),
            turn: None,
        }
    }

    fn request<'a>(&self, engine: &'a crate::invoke::Inference, input: Input) -> Request<'a> {
        engine.request(input, self.intent.clone())
    }

    pub(super) async fn authenticate(
        &self,
        gate: &InvocationAccess,
        category: &'static str,
        limit: i64,
    ) -> Result<chat::Invocation> {
        let invocation = gate
            .admission
            .authenticate(&self.digest, self.source, self.dedicated)
            .await?;
        gate.waiting
            .throttle_subject(category, invocation.grant.get(), limit)
            .await?;
        Ok(invocation)
    }
}

pub async fn system_one(
    State(engine): State<crate::invoke::Inference>,
    State(gate): State<InvocationAccess>,
    material: Credential,
    headers: HeaderMap,
    Json(request): Json<wire::native::system_one::Request>,
) -> Result<Response> {
    let input = request.input().ok_or(ErrorCode::InvalidInput)?;
    run(engine, gate, headers, material, input).await
}

pub async fn infer(
    State(engine): State<crate::invoke::Inference>,
    State(gate): State<InvocationAccess>,
    headers: HeaderMap,
    material: Credential,
    Json(input): Json<Chat>,
) -> Result<Response> {
    run(
        engine,
        gate,
        headers,
        material,
        Input::Conversation(input, Format::Chat),
    )
    .await
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
pub enum ResponseInput {
    Conversation(ResponsesRequest),
    Image(super::images::api::ImageTool),
    Search(search::Native),
    Video(super::av::video::Read),
}

pub async fn responses(
    State(engine): State<crate::invoke::Inference>,
    State(streaming): State<super::av::MediaStream>,
    State(generation): State<super::images::api::GenerationRequest>,
    headers: HeaderMap,
    material: Credential,
    Json(input): Json<ResponseInput>,
) -> Result<Response> {
    let input = match input {
        ResponseInput::Search(s) => {
            return run(engine, generation.access, headers, material, s.input()?).await;
        }
        ResponseInput::Video(input) => {
            return super::av::video::read(
                &streaming,
                &generation.access,
                &headers,
                material,
                input,
            )
            .await;
        }
        ResponseInput::Image(tool) => {
            return super::images::api::tool(generation, headers, material, tool).await;
        }
        ResponseInput::Conversation(chat) => chat,
    };
    run(
        engine,
        generation.access,
        headers,
        material,
        Input::Conversation(
            input.into_chat().ok_or(ErrorCode::InvalidInput)?,
            Format::Responses,
        ),
    )
    .await
}

pub async fn messages(
    State(engine): State<crate::invoke::Inference>,
    State(gate): State<InvocationAccess>,
    headers: HeaderMap,
    material: Credential,
    Json(input): Json<MessagesRequest>,
) -> Result<Response> {
    run(
        engine,
        gate,
        headers,
        material,
        Input::Conversation(
            input.into_chat().ok_or(ErrorCode::InvalidInput)?,
            Format::Messages,
        ),
    )
    .await
}

async fn run(
    engine: crate::invoke::Inference,
    gate: InvocationAccess,
    headers: HeaderMap,
    material: Credential,
    input: Input,
) -> Result<Response> {
    let mut material = material;
    let mut command = material.command(material.authenticate(&gate, "inference", 3000).await?);
    let request = material.request(&engine, input);
    let mut fallback = headers.get_all("x-nextapi-fallback-key").iter();
    if let Some(value) = fallback.next() {
        if fallback.next().is_some() || !request.input.valid() {
            return Err(ErrorCode::InvalidInput);
        }
        command
            .fallback(&request, async {
                let mut alternate = HeaderMap::new();
                alternate.insert("x-api-key", value.clone());
                material.digest = grant_digest(&alternate)?;
                material.authenticate(&gate, "inference", 3000).await
            })
            .await?;
    }
    respond(request, command, headers.contains_key("x-nextapi-timing")).await
}

async fn run_authenticated(
    engine: crate::invoke::Inference,
    headers: HeaderMap,
    material: Credential,
    invocation: chat::Invocation,
    input: Input,
) -> Result<Response> {
    respond(
        material.request(&engine, input),
        material.command(invocation),
        headers.contains_key("x-nextapi-timing"),
    )
    .await
}

async fn respond(request: Request<'_>, command: Invoke, diagnostics: bool) -> Result<Response> {
    let stream = request.input.stream();
    let speech =
        matches!(&request.input, Input::Action(a) if a.kind == wire::native::action::Kind::Tts);
    let (id, mut rx) = request.start(command, diagnostics, None)?;
    let response = async {
        let first = rx.recv().await.ok_or(ErrorCode::Unavailable)??;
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
        Ok::<_, DeliveryError>(
            ([("content-type", media), ("x-accel-buffering", "no")], body).into_response(),
        )
    }
    .await;
    let mut response = response.unwrap_or_else(IntoResponse::into_response);
    response.headers_mut().insert("x-call-id", id.into());
    Ok(response)
}

pub(super) fn grant_digest(headers: &HeaderMap) -> Result<Vec<u8>> {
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
    .ok_or(ErrorCode::Unauthenticated)?;
    Ok(digest(value))
}

pub async fn usage(
    State(usage): State<storage::PgUsage>,
    State(waiting): State<std::sync::Arc<storage::RedisWaitRoom>>,
    material: Credential,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Result<Json<serde_json::Value>> {
    use serde_json::json;

    if query.is_some() {
        return Err(ErrorCode::InvalidInput);
    }
    let usage = usage
        .grant_usage(&material.digest, material.source, material.dedicated)
        .await?;
    waiting
        .throttle_subject("discovery", usage.grant_id, 300)
        .await?;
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
        "timezone": "UTC", "tariff": usage.tariff
    })))
}
