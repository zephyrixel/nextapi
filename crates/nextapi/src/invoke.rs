//! Supervised transport, directory and persistence adapters for gateway::Invoke.
mod history;
mod objects;
mod relay;
mod wait;

use crate::{
    http::dto::ErrorCode,
    routing::{Route, Target},
};
use core_types::{AccountId, CallId, GroupId};
use gateway::{
    Invoke,
    chat::{
        self, Admit, Finish, Invocation, Lease, Permit, Plan, Proof, Runtime, Start,
        execution::{CommitError, Outcome},
    },
    invoke::{self, Binding, Failure, Planner, Rejection, Targets},
};
use pool::{WaitError, WaitRoom};
use providers::adaptation::{Intent, Purpose};
use std::sync::OnceLock;
use storage::pg::{catalog::Catalog, runs::AdmissionTiming};
use tokio::{
    sync::mpsc,
    time::{Duration, Instant, timeout},
};
use wire::{chat::Format, native::Input};

pub(crate) use wait::AdmissionLanes;
type Result<T, E = ErrorCode> = std::result::Result<T, E>;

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

pub(crate) struct DeliveryError {
    pub code: ErrorCode,
    pub retry_after: Option<u32>,
}

impl From<ErrorCode> for DeliveryError {
    fn from(code: ErrorCode) -> Self {
        Self {
            code,
            retry_after: None,
        }
    }
}

impl From<storage::StorageError> for DeliveryError {
    fn from(error: storage::StorageError) -> Self {
        ErrorCode::from(error).into()
    }
}

impl From<Rejection> for ErrorCode {
    fn from(reason: Rejection) -> Self {
        match reason {
            Rejection::InvalidInput => Self::InvalidInput,
            Rejection::Forbidden => Self::Forbidden,
            Rejection::Unsatisfied => Self::Unsatisfied,
        }
    }
}

impl From<Rejection> for DeliveryError {
    fn from(reason: Rejection) -> Self {
        ErrorCode::from(reason).into()
    }
}

impl From<WaitError> for DeliveryError {
    fn from(error: WaitError) -> Self {
        match error {
            WaitError::Full => ErrorCode::RateLimited,
            WaitError::Expired => ErrorCode::Capacity,
            WaitError::Unavailable => ErrorCode::Unavailable,
        }
        .into()
    }
}

type Delivery = Result<Vec<u8>, DeliveryError>;

#[derive(Clone)]
pub(crate) struct Inference(std::sync::Arc<Dependencies>);

impl Inference {
    pub(crate) fn new(dependencies: Dependencies) -> Self {
        Self(std::sync::Arc::new(dependencies))
    }

    pub(crate) fn request(&self, input: Input, intent: Intent) -> Request<'_> {
        Request {
            app: &self.0,
            input,
            intent,
        }
    }
}

pub(crate) struct Dependencies {
    pub deployment: crate::Deployment,
    pub admission: storage::PgAdmission,
    pub catalog: storage::PgCatalog,
    pub dispatch: storage::PgDispatch,
    pub account_checks: storage::PgAccountChecks,
    pub inference_access: storage::PgInferenceAccess,
    pub proxy_routes: storage::ProxyRoutes,
    pub provider_objects: storage::PgProviderObjects,
    pub search: storage::PgSearch,
    pub leases: storage::PgLeases,
    pub output_binding: storage::PgOutputBinding,
    pub settlement: storage::PgSettlement,
    pub model_routes: crate::routing::ModelRoutes,
    pub waiting: std::sync::Arc<storage::RedisWaitRoom>,
    pub tasks: tokio_util::task::TaskTracker,
    pub shutdown: tokio_util::sync::CancellationToken,
    #[cfg(feature = "fixtures")]
    pub hold_changes: storage::PgHoldChanges,
    pub lanes: AdmissionLanes,
    pub admission_budget: std::sync::Arc<tokio::sync::Semaphore>,
    pub inspection: crate::moderation::Inspection,
}

impl Dependencies {
    fn integrations(&self) -> Option<&std::sync::Arc<crate::integrations::Integrations>> {
        match &self.deployment {
            crate::Deployment::Integration(config) => Some(config),
            #[cfg(feature = "fixtures")]
            crate::Deployment::Fixtures { .. } => None,
        }
    }
}

struct Call {
    object: OnceLock<storage::pg::provider_objects::Change>,
    audio: Option<tokio::sync::Mutex<mpsc::Receiver<String>>>,
    history: OnceLock<Vec<u8>>,
    app: std::sync::Arc<Dependencies>,
    plan: Plan,
    input: Input,
    target: Targets<Target>,
    output: mpsc::Sender<Delivery>,
    started: Instant,
    timing: Option<Timing>,
}

pub(crate) struct Request<'a> {
    app: &'a std::sync::Arc<Dependencies>,
    pub input: Input,
    pub intent: Intent,
}

impl<'a> Planner for Request<'a> {
    type Catalog = Catalog;
    type Route = Route<'a>;
    type Target = Target;
    type Error = ErrorCode;

    fn input(&self) -> invoke::Input<'_> {
        invoke::Input {
            model: self.input.model(),
            operation: self.input.operation(),
            stream: self.input.stream(),
            chat: match &self.input {
                Input::Conversation(chat, _) => Some(chat),
                _ => None,
            },
        }
    }

    async fn declared(&self, group: GroupId, model: &str) -> Result<bool> {
        Ok(self.app.catalog.declares_model(group, model).await?)
    }

    async fn object(&mut self, invocation: &Invocation) -> Result<Option<Binding>> {
        objects::resolve(self.app, invocation, &mut self.input).await
    }

    async fn catalog(
        &self,
        group: GroupId,
        model: &str,
        meter: ledger::MeterSpec,
    ) -> Result<Catalog> {
        Ok(self
            .app
            .catalog
            .catalog_for(group, model, None, meter)
            .await?)
    }

    fn resolve(
        &self,
        catalog: &mut Catalog,
        operation: &str,
        dedicated: bool,
    ) -> Result<Vec<Route<'a>>> {
        self.app.model_routes.resolve(catalog, operation, dedicated)
    }

    async fn personalize(
        &self,
        catalog: &mut Catalog,
        invocation: &Invocation,
        previous: Option<CallId>,
        affinity: Option<&[u8]>,
    ) -> Result<()> {
        Ok(self
            .app
            .catalog
            .personalize(catalog, invocation, previous, affinity)
            .await?)
    }

    async fn restore(
        &mut self,
        invocation: &Invocation,
        call: CallId,
        model: &str,
        upstream: &str,
    ) -> Result<&inference::chat::Chat> {
        let operation = self.input.operation();
        let Input::Conversation(chat, _) = &mut self.input else {
            return Err(ErrorCode::InvalidInput);
        };
        let call = call.get();
        let mut sealed = self
            .app
            .dispatch
            .conversation(invocation, call, model)
            .await?;
        let raw = self
            .app
            .integrations()
            .ok_or(ErrorCode::Unsatisfied)?
            .open(&history::context(call, operation, upstream), &mut sealed)
            .map_err(|_| ErrorCode::Unsatisfied)?;
        chat.native.prefix = serde_json::from_slice(raw).map_err(|_| ErrorCode::Unavailable)?;
        Ok(chat)
    }

    fn prepare(&self, catalog: &Catalog, route: &Route<'a>) -> Result<(Target, u32)> {
        route.prepare(
            catalog.route.platform.as_str(),
            &self.input,
            catalog.display_upstream,
            &self.intent,
        )
    }
}

impl Request<'_> {
    pub async fn count(mut self, command: Invoke, local: bool) -> Result<u32> {
        let app = self.app;
        let _permit = app
            .admission_budget
            .try_acquire()
            .map_err(|_| ErrorCode::Capacity)?;
        let config = app.integrations().ok_or(ErrorCode::Unsatisfied)?;
        let (plan, route) = command.count_plan(&mut self).await?;
        use providers::connector::Protocol;
        let (provider, platform, protocol, model) = match route {
            Route::Remote {
                provider,
                platform,
                protocol: protocol @ (Protocol::Messages | Protocol::Responses | Protocol::Generate),
                model,
            } if local || matches!(platform, "claude" | "openai" | "gemini" | "antigravity") => {
                (provider, platform, protocol, model)
            }
            _ => return Err(ErrorCode::Unsatisfied),
        };
        let request = protocol
            .prepare(
                model,
                &self.input,
                platform,
                false,
                &self.intent,
                Purpose::Count,
            )
            .map_err(crate::http::adaptation_error)?;
        let account = plan.candidate(None).ok_or(ErrorCode::Unsatisfied)?;
        if local {
            return request
                .estimated_input_tokens()
                .ok_or(ErrorCode::InvalidInput);
        }
        let (client, tokens, facts) = config
            .credentials(
                &app.inference_access,
                &app.proxy_routes,
                &plan,
                account,
                provider,
            )
            .await?;
        client
            .count_tokens(&tokens, &request, &facts, model)
            .await
            .map_err(|error| match error {
                providers::oauth::Error::Limited => ErrorCode::RateLimited,
                _ => ErrorCode::Upstream,
            })
    }

    fn runtime(
        self,
        plan: Plan,
        target: Targets<Target>,
        output: mpsc::Sender<Delivery>,
        started: Instant,
        timing: Option<Timing>,
        audio: Option<mpsc::Receiver<String>>,
    ) -> Call {
        if let Some(t) = &timing {
            t.planned.get_or_init(Instant::now);
        }
        Call {
            object: OnceLock::new(),
            audio: audio.map(tokio::sync::Mutex::new),
            history: OnceLock::new(),
            app: self.app.clone(),
            plan,
            input: self.input,
            target,
            output,
            started,
            timing,
        }
    }

    pub fn start(
        self,
        command: Invoke,
        diagnostics: bool,
        audio: Option<mpsc::Receiver<String>>,
    ) -> Result<(i64, mpsc::Receiver<Delivery>)> {
        let Self { app, input, intent } = self;
        let started = Instant::now();
        if !input.valid() {
            return Err(ErrorCode::InvalidInput);
        }
        let capacity = app
            .admission_budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| ErrorCode::Capacity)?;
        let id = command.invocation.id.get();
        let timing = (input.stream() && diagnostics).then(Timing::default);
        if let Some(t) = &timing {
            t.authenticated.get_or_init(Instant::now);
        }
        let (output, rx) = mpsc::channel(8);
        let services = app.clone();
        let audit = command.invocation.clone();
        app.tasks.spawn(async move {
            let _capacity = capacity;
            let request = Request {
                app: &services,
                input,
                intent,
            };
            let result = command
                .run(
                    request,
                    |request, plan, target| {
                        request.runtime(plan, target, output.clone(), started, timing, audio)
                    },
                    Call::exchange,
                )
                .await;
            if let Err(failure) = result {
                let (cause, mut error) = match failure {
                    Failure::Selection(error) if matches!(error.code, ErrorCode::Unsatisfied) => {
                        ("no_candidate", error)
                    }
                    Failure::Selection(error) | Failure::Admission(error) => ("admission", error),
                    Failure::Content(error) => ("content", error),
                    Failure::Relay(cause, error) => (
                        match cause {
                            "model_permission" | "authorization" | "upstream_limit"
                            | "deadline" | "unavailable" | "connect" | "open" | "content" => cause,
                            _ => "delivery",
                        },
                        error,
                    ),
                };
                let ms = started.elapsed().as_millis().min(i32::MAX as u128) as i32;
                match services.dispatch.report_error(&audit, cause, ms).await {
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
}

impl Runtime for Call {
    async fn refusal(&self) {
        let _ = crate::moderation::provider_refusal(
            &self.app.inspection.detectors.moderation_store,
            self.plan.invocation(),
            self.plan.affinity(),
        )
        .await;
    }

    async fn record_retry(&self, lease: Lease, cause: &'static str) {
        let _ = self.app.dispatch.record_retry(lease, cause).await;
    }

    async fn finish(&self, cmd: Finish) -> Result<(), CommitError<DeliveryError>> {
        self.app
            .settlement
            .finish_native(
                cmd,
                self.history.get().map(Vec::as_slice),
                self.object.get(),
            )
            .await
            .map_err(|error| match error {
                storage::StorageError::CommitUnknown => CommitError::Unknown(error.into()),
                _ => CommitError::Failed(error.into()),
            })?;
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
