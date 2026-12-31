pub(super) mod grok;
pub(super) mod history;
pub(super) mod models;
pub(super) mod objects;
mod relay;
pub(super) mod search;
use crate::routing::Target;
use providers::adaptation::{AdaptationError, Intent, Purpose};

pub(crate) fn adaptation_error(error: AdaptationError) -> ErrorCode {
    match error {
        AdaptationError::Invalid | AdaptationError::ToolCollision => ErrorCode::InvalidInput,
        AdaptationError::Capability => ErrorCode::Unsatisfied,
        AdaptationError::Binding => ErrorCode::Unavailable,
    }
}
pub(super) mod socket;
mod wait;
use super::{common::*, dto::ErrorCode};
use ::inference::chat::Chat;
use axum::body::Body;
use gateway::chat::{self, Finish, Lease, Permit, Plan, Proof, Runtime, execution::Outcome};
use std::sync::OnceLock;
use storage::pg::runs::AdmissionTiming;
use tokio::{
    sync::mpsc,
    time::{Duration, Instant, timeout},
};
use tokio_stream::{StreamExt, wrappers::ReceiverStream};
pub(crate) use wait::AdmissionLanes;
use wire::chat::{Format, MessagesRequest, ResponsesRequest};
use wire::native::Input;

// The first occurrence of each event is measured on a single monotonic clock.
// Only an explicitly instrumented stream formats a timing comment.
#[derive(Default)]
struct Timing {
    authenticated: OnceLock<Instant>,
    planned: OnceLock<Instant>,
    admission: OnceLock<AdmissionTiming>,
    admitted: OnceLock<Instant>,
    upstream_open: OnceLock<Instant>,
    upstream_frame: OnceLock<Instant>,
    bind: OnceLock<Instant>,
    first_write: OnceLock<Instant>,
    upstream_end: OnceLock<Instant>,
    finish: OnceLock<Instant>,
}

impl Timing {
    fn comment(&self, started: Instant) -> Vec<u8> {
        use std::fmt::Write;
        let mut line = String::from(": nextapi-timing");
        let a = self.admission.get();
        for (name, point) in [
            ("authenticated", self.authenticated.get()),
            ("planned", self.planned.get()),
            ("requested", a.and_then(|t| t.requested.as_ref())),
            ("connected", a.and_then(|t| t.connected.as_ref())),
            ("begun", a.and_then(|t| t.begun.as_ref())),
            ("validated", a.and_then(|t| t.validated.as_ref())),
            ("locked", a.and_then(|t| t.locked.as_ref())),
            ("counted", a.and_then(|t| t.counted.as_ref())),
            ("reserved", a.and_then(|t| t.reserved.as_ref())),
            ("staged", a.and_then(|t| t.staged.as_ref())),
            ("committed", a.and_then(|t| t.committed.as_ref())),
            ("admitted", self.admitted.get()),
            ("upstream_open", self.upstream_open.get()),
            ("upstream_frame", self.upstream_frame.get()),
            ("bind", self.bind.get()),
            ("first_write", self.first_write.get()),
            ("upstream_end", self.upstream_end.get()),
            ("finish", self.finish.get()),
            ("terminal_write", Some(&Instant::now())),
        ] {
            if let Some(t) = point {
                let _ = write!(line, " {name}_us={}", t.duration_since(started).as_micros());
            }
        }
        line.push_str("\n\n");
        line.into_bytes()
    }
}

struct DeliveryError {
    code: ErrorCode,
    cause: Option<&'static str>,
    retry_after: Option<u32>,
}

impl From<ErrorCode> for DeliveryError {
    fn from(code: ErrorCode) -> Self {
        Self {
            code,
            cause: None,
            retry_after: None,
        }
    }
}

impl From<storage::StorageError> for DeliveryError {
    fn from(error: storage::StorageError) -> Self {
        ErrorCode::from(error).into()
    }
}

impl IntoResponse for DeliveryError {
    fn into_response(self) -> Response {
        self.code.response(self.retry_after)
    }
}

type Delivery = Result<Vec<u8>, DeliveryError>;

struct Call {
    object: OnceLock<storage::pg::provider_objects::Change>,
    audio: Option<tokio::sync::Mutex<mpsc::Receiver<String>>>,
    history: OnceLock<Vec<u8>>,
    app: Services,
    plan: Plan,
    input: Input,
    target: Target,
    output: mpsc::Sender<Delivery>,
    started: Instant,
    timing: Option<Timing>,
}

/// Carries the verified transport source across upgrades. A socket stores
/// neither a grant id nor a decision that could outlive a policy change.
pub(super) struct Credential {
    intent: Intent,
    dedicated: bool,
    digest: Vec<u8>,
    source: std::net::IpAddr,
    previous: Option<i64>,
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
            .map(|v| id(v.to_str().map_err(|_| ErrorCode::InvalidInput)?))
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
    pub(super) async fn authenticate(
        &self,
        app: &Services,
        category: &'static str,
        limit: i64,
    ) -> Result<chat::Invocation> {
        let invocation = app
            .store
            .authenticate(&self.digest, self.source, self.dedicated)
            .await?;
        app.waiting
            .throttle_subject(category, invocation.grant.get(), limit)
            .await?;
        Ok(invocation)
    }
}

pub async fn system_one(
    State(app): State<Services>,
    material: Credential,
    headers: HeaderMap,
    Json(request): Json<wire::native::system_one::Request>,
) -> Result<Response> {
    let input = request.input().ok_or(ErrorCode::InvalidInput)?;
    run(app, headers, material, input).await
}

pub async fn infer(
    State(app): State<Services>,
    headers: HeaderMap,
    material: Credential,
    Json(input): Json<Chat>,
) -> Result<Response> {
    run(
        app,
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
    State(app): State<Services>,
    headers: HeaderMap,
    material: Credential,
    Json(input): Json<ResponseInput>,
) -> Result<Response> {
    let input = match input {
        ResponseInput::Search(s) => return run(app, headers, material, s.input()?).await,
        ResponseInput::Video(input) => {
            return super::av::video::read(&app, &headers, material, input).await;
        }
        ResponseInput::Image(tool) => {
            return super::images::api::tool(app, headers, material, tool).await;
        }
        ResponseInput::Conversation(chat) => chat,
    };
    run(
        app,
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
    State(app): State<Services>,
    headers: HeaderMap,
    material: Credential,
    Json(input): Json<MessagesRequest>,
) -> Result<Response> {
    run(
        app,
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
    app: Services,
    headers: HeaderMap,
    material: Credential,
    input: Input,
) -> Result<Response> {
    let mut material = material;
    let mut invocation = material.authenticate(&app, "inference", 3000).await?;
    // A preference is opt-in and one hop. Never move history or provider objects
    // between grants, or reinterpret malformed requests as routing failures.
    let mut fallback = headers.get_all("x-nextapi-fallback-key").iter();
    if let Some(value) = fallback.next() {
        if fallback.next().is_some()
            || !input.valid()
            || history::pinned(&input, material.previous)?.is_some()
            || material.affinity.is_some()
            || !matches!(input, Input::Conversation(..))
        {
            return Err(ErrorCode::InvalidInput);
        }
        if !app
            .store
            .declares_model(invocation.group.get(), input.model())
            .await?
        {
            let mut alternate = HeaderMap::new();
            alternate.insert("x-api-key", value.clone());
            material.digest = grant_digest(&alternate)?;
            let target = material.authenticate(&app, "inference", 3000).await?;
            if target.user != invocation.user || target.group == invocation.group {
                return Err(ErrorCode::Forbidden);
            }
            invocation = target;
        }
    }
    run_authenticated(app, headers, material, invocation, input).await
}

async fn run_authenticated(
    app: Services,
    headers: HeaderMap,
    material: Credential,
    invocation: chat::Invocation,
    input: Input,
) -> Result<Response> {
    let stream = input.stream();
    let speech = matches!(&input,Input::Action(a) if a.kind==wire::native::action::Kind::Tts);
    let (id, mut rx) = start_invocation(
        &app,
        &material,
        invocation,
        input,
        headers.contains_key("x-nextapi-timing"),
        None,
        None,
    )
    .await?;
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

// HTTP and socket clients share one supervisor and bounded delivery queue.
// Authentication precedes the call id, later errors retain that id on HTTP.
async fn start_invocation(
    app: &Services,
    material: &Credential,
    invocation: chat::Invocation,
    mut input: Input,
    diagnostics: bool,
    turn: Option<Vec<u8>>,
    audio: Option<mpsc::Receiver<String>>,
) -> Result<(i64, mpsc::Receiver<Delivery>)> {
    let started = Instant::now();
    if !input.valid() {
        return Err(ErrorCode::InvalidInput);
    }
    let capacity = app
        .admission_budget
        .clone()
        .try_acquire_owned()
        .map_err(|_| ErrorCode::Capacity)?;
    let id = invocation.id.get();
    let dedicated = invocation.dedicated;
    let intent = material.intent.clone();
    let previous = material.previous;
    let affinity = material.affinity.clone();
    let timing = (input.stream() && diagnostics).then(Timing::default);
    if let Some(t) = &timing {
        t.authenticated.get_or_init(Instant::now);
    }
    let (output, rx) = mpsc::channel(8);
    let services = app.clone();
    let audit = invocation.clone();
    app.tasks.spawn(async move {
        let _capacity = capacity;
        let mut planning = true;
        let result = async {
            let object = objects::resolve(&services, &invocation, &mut input).await?;
            let operation = input.operation();
            let meter = gateway::meter::spec(
                inference::CallOperation::named(operation).ok_or(ErrorCode::Unsatisfied)?,
            );
            let mut catalog = services
                .catalog
                .catalog_for(invocation.group, input.model(), None, meter)
                .await?;
            let routes = services
                .deployment
                .resolve(&mut catalog, operation, dedicated)?;
            let pinned = history::pinned(&input, previous)?;
            services
                .catalog
                .personalize(&mut catalog, &invocation, pinned, affinity.as_deref())
                .await?;
            if let Some(object) = &object {
                if pinned.is_some_and(|id| id.get() != object.call_id) {
                    return Err(ErrorCode::Unsatisfied.into());
                }
                catalog.pin(object.account_id, object.authorization_generation)?;
            }
            let first = *catalog
                .selection
                .candidates
                .first()
                .ok_or(ErrorCode::Unsatisfied)?;
            let route = routes
                .iter()
                .find(|r| r.accepts(catalog.provider(first)))
                .ok_or(ErrorCode::Unsatisfied)?;
            planning = false;
            let upstream = route.model(&catalog.route.model);
            if object.is_some_and(|o| o.upstream != upstream) {
                return Err(ErrorCode::Unsatisfied.into());
            }
            history::restore(
                &services,
                &invocation,
                &mut input,
                upstream,
                &catalog.route.model,
            )
            .await?;
            // All members of an explicit pool must be able to represent the request.
            // Freeze each prepared request before reserving the largest applicable bound.
            let (target, bound) = if routes.len() == 1 {
                route.prepare(
                    catalog.route.platform.as_str(),
                    &input,
                    catalog.display_upstream,
                    &intent,
                )?
            } else {
                let mut entries = std::collections::BTreeMap::new();
                let mut limit = 0;
                for &account in &catalog.selection.candidates {
                    let selected = routes
                        .iter()
                        .find(|r| r.accepts(catalog.provider(account)))
                        .ok_or(ErrorCode::Unsatisfied)?;
                    let (target, bound) = selected.prepare(
                        catalog.route.platform.as_str(),
                        &input,
                        catalog.display_upstream,
                        &intent,
                    )?;
                    entries.insert(account, target);
                    limit = limit.max(bound);
                }
                (Target::Pool(entries), limit)
            };
            let plan = catalog
                .into_plan(invocation, input.stream(), bound, turn)?
                .with_affinity(affinity);
            if let Some(t) = &timing {
                t.planned.get_or_init(Instant::now);
            }
            let call = Call {
                object: OnceLock::new(),
                audio: audio.map(tokio::sync::Mutex::new),
                history: OnceLock::new(),
                app: services.clone(),
                plan,
                input,
                target,
                output: output.clone(),
                started,
                timing,
            };
            gateway::Invoke::new(&call, call.plan.candidate_count())
                .run()
                .await
        }
        .await;
        if let Err(mut error) = result {
            let cause = error.cause.unwrap_or(
                if planning && matches!(error.code, ErrorCode::Unsatisfied) {
                    "no_candidate"
                } else {
                    "admission"
                },
            );
            let ms = started.elapsed().as_millis().min(i32::MAX as u128) as i32;
            match services.store.report_error(&audit, cause, ms).await {
                Ok(Some(rule)) => {
                    error.code = match rule.public_status {
                        422 => ErrorCode::Unsatisfied,
                        429 => ErrorCode::RateLimited,
                        502 => ErrorCode::Upstream,
                        504 => ErrorCode::Timeout,
                        _ => ErrorCode::Unavailable,
                    };
                    error.retry_after = rule.retry_seconds.map(|n| n as u32);
                }
                Err(_) => eprintln!("gateway error storage unavailable"),
                Ok(None) => {}
            }
            let _ = timeout(Duration::from_secs(5), output.send(Err(error))).await;
        }
    });
    Ok((id, rx))
}

impl Runtime for Call {
    type Error = DeliveryError;
    async fn start(&self, previous: Option<Lease>) -> Result<Permit, DeliveryError> {
        let account = self
            .plan
            .candidate(previous)
            .ok_or(ErrorCode::Unsatisfied)?;
        super::moderation::inspect(
            &self.app,
            self.plan.invocation(),
            self.plan.affinity(),
            Some(account.get()),
            super::moderation::Material::Prompt(&self.input),
        )
        .await
        .map_err(|code| DeliveryError {
            code,
            cause: Some("content"),
            retry_after: None,
        })?;
        let permit = self.acquire(previous).await?;
        if let Some(t) = &self.timing {
            t.admitted.get_or_init(Instant::now);
        }
        Ok(permit)
    }
    async fn relay(&self, permit: Permit) -> Outcome<DeliveryError> {
        let lease = permit.lease();
        let mut result = self.exchange(permit).await;
        if let Outcome::Interrupted {
            cause,
            proof,
            bound,
            error,
        } = &mut result
        {
            if *cause == "content" {
                let _ = super::moderation::provider_refusal(
                    &self.app,
                    self.plan.invocation(),
                    self.plan.affinity(),
                )
                .await;
            }
            error.cause = Some(match *cause {
                "model_permission" | "authorization" | "upstream_limit" | "deadline"
                | "unavailable" | "connect" | "open" | "content" => *cause,
                _ => "delivery",
            });
            if chat::retry(
                *proof,
                *bound,
                lease.generation,
                self.plan.candidate_count(),
                cause,
            ) {
                let _ = self.app.store.record_retry(lease, cause).await;
            }
        }
        result
    }
    async fn finish(&self, cmd: Finish) -> Result<(), DeliveryError> {
        let result = self
            .app
            .settlement
            .finish_native(
                cmd,
                self.history.get().map(Vec::as_slice),
                self.object.get(),
            )
            .await;
        if matches!(result, Err(storage::StorageError::CommitUnknown)) {
            // The locked root returns the exact previous result or performs C.
            self.app
                .settlement
                .finish_native(
                    cmd,
                    self.history.get().map(Vec::as_slice),
                    self.object.get(),
                )
                .await?;
        } else {
            result?
        }
        if let Some(t) = &self.timing {
            t.finish.get_or_init(Instant::now);
        }
        Ok(())
    }
    async fn after_commit(&self, lease: Lease, terminal: Option<Vec<u8>>) {
        // Neither a slow reader nor a slow wakeup should delay the other.
        // Keep both in the supervised call, with no detached task.
        let deliver = async {
            if let Some(body) = terminal
                && let Ok(Ok(slot)) = timeout(Duration::from_secs(5), self.output.reserve()).await
            {
                // Both clients stop at the terminal event. Diagnostics precede
                // it in the same chunk, without waiting for delivery bookkeeping.
                slot.send(Ok(if let Some(t) = &self.timing {
                    let mut bytes = t.comment(self.started);
                    bytes.extend(body);
                    bytes
                } else {
                    body
                }));
                let _ = self.app.settlement.delivered(lease).await;
            }
        };
        tokio::join!(
            deliver,
            self.app.waiting.wake(lease.account.get()),
            self.app.waiting.wake(self.plan.invocation().user.get())
        );
    }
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
    State(app): State<Services>,
    material: Credential,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Result<Json<serde_json::Value>> {
    use serde_json::json;

    if query.is_some() {
        return Err(ErrorCode::InvalidInput);
    }
    let usage = app
        .store
        .grant_usage(&material.digest, material.source, material.dedicated)
        .await?;
    app.waiting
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
