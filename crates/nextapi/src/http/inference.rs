mod relay;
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

struct Call {
    app: Services,
    plan: Plan,
    input: Chat,
    format: Format,
    output: mpsc::Sender<Result<Vec<u8>>>,
    started: Instant,
    timing: Option<Timing>,
}

pub async fn infer(
    State(app): State<Services>,
    headers: HeaderMap,
    Json(input): Json<Chat>,
) -> Result<Response> {
    run(app, headers, input, Format::Chat).await
}

pub async fn responses(
    State(app): State<Services>,
    headers: HeaderMap,
    Json(input): Json<ResponsesRequest>,
) -> Result<Response> {
    run(
        app,
        headers,
        input.into_chat().ok_or(ErrorCode::InvalidInput)?,
        Format::Responses,
    )
    .await
}

pub async fn messages(
    State(app): State<Services>,
    headers: HeaderMap,
    Json(input): Json<MessagesRequest>,
) -> Result<Response> {
    run(
        app,
        headers,
        input.into_chat().ok_or(ErrorCode::InvalidInput)?,
        Format::Messages,
    )
    .await
}

async fn run(app: Services, headers: HeaderMap, input: Chat, format: Format) -> Result<Response> {
    let material = grant_digest(&headers)?;
    let stream = input.stream;
    let (id, mut rx) = invoke(
        &app,
        &material,
        input,
        format,
        headers.contains_key("x-nextapi-timing"),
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
            ("application/json", Body::from(first))
        };
        Ok::<_, ErrorCode>(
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
async fn invoke(
    app: &Services,
    material: &[u8],
    input: Chat,
    format: Format,
    diagnostics: bool,
    turn: Option<Vec<u8>>,
) -> Result<(i64, mpsc::Receiver<Result<Vec<u8>>>)> {
    let started = Instant::now();
    if !input.valid() {
        return Err(ErrorCode::InvalidInput);
    }
    let capacity = app
        .admission
        .clone()
        .try_acquire_owned()
        .map_err(|_| ErrorCode::Capacity)?;
    let invocation = app.store.authenticate(material).await?;
    let id = invocation.id.get();
    let timing = (input.stream && diagnostics).then(Timing::default);
    if let Some(t) = &timing {
        t.authenticated.get_or_init(Instant::now);
    }
    let (output, rx) = mpsc::channel(8);
    let services = app.clone();
    app.tasks.spawn(async move {
        let _capacity = capacity;
        let result = async {
            if !chat::moderate(&input) {
                return Err(ErrorCode::Forbidden);
            }
            let mut plan = services
                .store
                .plan(
                    invocation,
                    input.model.clone(),
                    input.stream,
                    input.max_tokens.unwrap_or(30).max(30),
                )
                .await?;
            if !providers::simulated::SimulatedConnector::supports_history(
                &plan.platform,
                format,
                &input,
            ) {
                return Err(ErrorCode::Unsatisfied);
            }
            plan.turn_digest = turn;
            if let Some(t) = &timing {
                t.planned.get_or_init(Instant::now);
            }
            let call = Call {
                app: services,
                plan,
                input,
                format,
                output: output.clone(),
                started,
                timing,
            };
            chat::execution::execute(&call, call.plan.candidates.len()).await
        }
        .await;
        if let Err(error) = result {
            let _ = timeout(Duration::from_secs(5), output.send(Err(error))).await;
        }
    });
    Ok((id, rx))
}

impl Runtime for Call {
    type Error = ErrorCode;
    async fn start(&self, previous: Option<Lease>) -> Result<Permit> {
        let permit = self.acquire(previous).await?;
        if let Some(t) = &self.timing {
            t.admitted.get_or_init(Instant::now);
        }
        Ok(permit)
    }
    async fn relay(&self, permit: Permit) -> Outcome {
        self.exchange(permit).await
    }
    async fn finish(&self, cmd: Finish) -> Result<()> {
        let result = self.app.store.finish(cmd).await;
        if matches!(result, Err(storage::StorageError::CommitUnknown)) {
            // The locked root returns the exact previous result or performs C.
            self.app.store.finish(cmd).await?;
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
                let _ = self.app.store.delivered(lease).await;
            }
        };
        tokio::join!(
            deliver,
            self.app.waiting.wake(lease.account.get()),
            self.app.waiting.wake(self.plan.invocation.user.get())
        );
    }
    fn failed(&self, _proof: Proof) -> ErrorCode {
        ErrorCode::Upstream
    }
}

pub(super) fn grant_digest(headers: &HeaderMap) -> Result<Vec<u8>> {
    let value = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .or_else(|| headers.get("x-api-key").and_then(|h| h.to_str().ok()))
        .ok_or(ErrorCode::Unauthenticated)?;
    Ok(digest(value))
}
