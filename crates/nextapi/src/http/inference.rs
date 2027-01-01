pub(super) mod grok;
pub(super) mod history;
pub(super) mod models;
pub(super) mod objects;
pub(super) mod search;

use super::{common::*, dto::ErrorCode};
use crate::invoke::Request;
use ::inference::chat::Chat;
use gateway::{Invoke, chat};
use wire::chat::{Format, MessagesRequest, ResponsesRequest};
use wire::native::Input;

#[derive(Clone)]
pub(crate) struct LiveCalls {
    pub(crate) engine: crate::invoke::Driver,
    pub(crate) gate: InvocationAccess,
    pub(crate) tasks: tokio_util::task::TaskTracker,
    pub(crate) shutdown: tokio_util::sync::CancellationToken,
}

impl api::http::inference::socket::SocketOperations for LiveCalls {
    async fn authorize(&self, credential: &Credential) -> Result<(), api::http::error::Error> {
        self.gate.authenticate(credential, "socket", 60).await?;
        Ok(())
    }

    async fn start_turn(
        &self,
        credential: &Credential,
        input: Input,
        turn: Vec<u8>,
    ) -> Result<api::http::inference::socket::Frames, api::http::error::Error> {
        let invocation = self
            .gate
            .authenticate(credential, "inference", 3000)
            .await?;
        let mut command = credential.command(invocation);
        command.turn = Some(turn);
        let (_, frames) = credential
            .request(&self.engine, input)
            .start(command, false, None)
            .map_err(|error| api::http::error::Error::from(error.code))?;
        Ok(frames)
    }
}

#[derive(Clone)]
pub(crate) struct InvocationAccess {
    pub(crate) admission: storage::PgAdmission,
    pub(crate) waiting: std::sync::Arc<storage::RedisWaitRoom>,
}
pub(super) use api::http::inference::Credential;

pub(super) trait InvocationCredential {
    fn request<'a>(&self, engine: &'a crate::invoke::Driver, input: Input) -> Request<'a>;
    async fn authenticate(
        &self,
        gate: &InvocationAccess,
        category: &'static str,
        limit: i64,
    ) -> Result<chat::Invocation>;
}

impl InvocationCredential for Credential {
    fn request<'a>(&self, engine: &'a crate::invoke::Driver, input: Input) -> Request<'a> {
        engine.request(input, self.intent.clone())
    }

    async fn authenticate(
        &self,
        gate: &InvocationAccess,
        category: &'static str,
        limit: i64,
    ) -> Result<chat::Invocation> {
        Ok(gate.authenticate(self, category, limit).await?)
    }
}

impl InvocationAccess {
    async fn authenticate(
        &self,
        credential: &Credential,
        category: &'static str,
        limit: i64,
    ) -> std::result::Result<chat::Invocation, application::write::Failure> {
        let invocation = self
            .admission
            .authenticate(&credential.digest, credential.source, credential.dedicated)
            .await?;
        self.waiting
            .throttle_subject(category, invocation.grant.get(), limit)
            .await?;
        Ok(invocation)
    }
}

pub async fn system_one(
    State((engine, gate)): State<(crate::invoke::Driver, InvocationAccess)>,
    material: Credential,
    headers: HeaderMap,
    Json(request): Json<wire::native::system_one::Request>,
) -> Result<Response> {
    let input = request.input().ok_or(ErrorCode::InvalidInput)?;
    run(engine, gate, headers, material, input).await
}

pub async fn infer(
    State((engine, gate)): State<(crate::invoke::Driver, InvocationAccess)>,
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

#[derive(Clone)]
pub(super) struct Responses {
    pub engine: crate::invoke::Driver,
    pub video: super::av::MediaStream,
    pub images: super::images::api::GenerationRequest,
}

impl api::http::inference::ResponseOperations for Responses {
    async fn conversation(
        &self,
        headers: HeaderMap,
        material: Credential,
        input: Input,
    ) -> Response {
        run(
            self.engine.clone(),
            self.images.access.clone(),
            headers,
            material,
            input,
        )
        .await
        .unwrap_or_else(IntoResponse::into_response)
    }

    async fn image(
        &self,
        headers: HeaderMap,
        material: Credential,
        input: api::http::media::images::ImageTool,
    ) -> Response {
        super::images::api::generate(
            self.images.clone(),
            headers,
            material,
            input.generation(),
            true,
        )
        .await
        .unwrap_or_else(IntoResponse::into_response)
    }

    async fn video(
        &self,
        headers: HeaderMap,
        material: Credential,
        input: api::http::media::video::Read,
    ) -> Response {
        super::av::video::understand(&self.video, &self.images.access, &headers, material, input)
            .await
            .unwrap_or_else(IntoResponse::into_response)
    }
}

pub async fn messages(
    State((engine, gate)): State<(crate::invoke::Driver, InvocationAccess)>,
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
    engine: crate::invoke::Driver,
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
                material.digest = api::http::inference::grant_digest(&alternate)?;
                material.authenticate(&gate, "inference", 3000).await
            })
            .await?;
    }
    respond(request, command, headers.contains_key("x-nextapi-timing")).await
}

pub(super) async fn run_authenticated(
    engine: crate::invoke::Driver,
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
    let (id, rx) = match request.start(command, diagnostics, None) {
        Ok(started) => started,
        Err(failure) => return Ok(api::http::error::delivery_response(failure)),
    };
    Ok(api::http::inference::deliver(id, rx, stream, speech).await)
}

pub async fn usage(
    State((usage, waiting)): State<(storage::PgUsage, std::sync::Arc<storage::RedisWaitRoom>)>,
    material: Credential,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Result<Json<serde_json::Value>> {
    use serde_json::json;

    if query.is_some() {
        return Err(ErrorCode::InvalidInput);
    }
    let (usage, tariff, factor) = usage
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
        "timezone": "UTC", "tariff": api::http::control::tariffs::UsageTariff::new(tariff, factor)
    })))
}
