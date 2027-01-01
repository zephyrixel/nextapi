//! Supervised transport, directory and persistence adapters for gateway::Invoke.
mod history;
mod objects;
mod relay;
mod wait;

use crate::{
    Error,
    routing::{Route, Target},
};
use core_types::{AccountId, CallId, GroupId};
use gateway::invoke::delivery::{DeliveryError, FailureCode};
use gateway::{
    Invoke,
    call::{self as chat, Admit, Finish, Invocation, Lease, Permit, Plan, Proof, Start},
    invoke::admission::{CommitError, Outcome, Runtime},
    invoke::{self, Binding, Catalog, Failure, Planner, Rejection, Targets},
};
use pool::WaitRoom;
use providers::adaptation::{Intent, Purpose};
use std::sync::OnceLock;
use storage::pg::runs::AdmissionTiming;
use tokio::{
    sync::mpsc,
    time::{Duration, Instant, timeout},
};
use wire::native::Input;

pub use wait::AdmissionLanes;
type Result<T, E = Error> = std::result::Result<T, E>;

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

impl From<Error> for DeliveryError {
    fn from(error: Error) -> Self {
        let code = match error {
            Error::InvalidInput => FailureCode::InvalidInput,
            Error::Unauthenticated => FailureCode::Unauthenticated,
            Error::Forbidden => FailureCode::Forbidden,
            Error::NotFound => FailureCode::NotFound,
            Error::Conflict => FailureCode::Conflict,
            Error::RevisionMismatch => FailureCode::RevisionMismatch,
            Error::Unsatisfied => FailureCode::Unsatisfied,
            Error::RateLimited => FailureCode::RateLimited,
            Error::Capacity => FailureCode::Capacity,
            Error::Upstream => FailureCode::Upstream,
            Error::Unavailable => FailureCode::Unavailable,
            Error::Timeout => FailureCode::Timeout,
        };
        Self::from_code(code)
    }
}

impl From<Rejection> for Error {
    fn from(reason: Rejection) -> Self {
        match reason {
            Rejection::InvalidInput => Self::InvalidInput,
            Rejection::Forbidden => Self::Forbidden,
            Rejection::Unsatisfied => Self::Unsatisfied,
        }
    }
}

type Delivery = Result<Vec<u8>, DeliveryError>;

#[derive(Clone)]
pub struct Driver(std::sync::Arc<Services>);

struct Services {
    planning: Planning,
    execution: Execution,
    tasks: tokio_util::task::TaskTracker,
    admission_budget: std::sync::Arc<tokio::sync::Semaphore>,
}

struct Planning {
    catalog: storage::PgCatalog,
    model_routes: crate::routing::ModelRoutes,
}

impl Driver {
    pub fn new(dependencies: DriverConfig) -> Self {
        Self(std::sync::Arc::new(Services {
            tasks: dependencies.tasks,
            admission_budget: dependencies.admission_budget,
            planning: Planning {
                catalog: dependencies.catalog,
                model_routes: dependencies.model_routes,
            },
            execution: Execution {
                deployment: dependencies.deployment,
                admission: dependencies.admission,
                dispatch: dependencies.dispatch,
                account_checks: dependencies.account_checks,
                inference_access: dependencies.inference_access,
                proxy_routes: dependencies.proxy_routes,
                provider_objects: dependencies.provider_objects,
                search: dependencies.search,
                leases: dependencies.leases,
                output_binding: dependencies.output_binding,
                settlement: dependencies.settlement,
                waiting: dependencies.waiting,
                shutdown: dependencies.shutdown,
                #[cfg(feature = "fixtures")]
                hold_changes: dependencies.hold_changes,
                lanes: dependencies.lanes,
                inspection: dependencies.inspection,
            },
        }))
    }

    pub fn request(&self, input: Input, intent: Intent) -> Request<'_> {
        Request {
            app: &self.0,
            input,
            intent,
        }
    }
}

#[derive(Clone)]
pub enum Backend {
    Configured(std::sync::Arc<crate::credentials::InferenceCredentials>),
    #[cfg(feature = "fixtures")]
    Fixture(providers::simulated::SimulatedConnector),
}

pub struct DriverConfig {
    pub deployment: Backend,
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

impl Backend {
    fn sealer(&self) -> Option<&crate::sealing::Sealer> {
        self.integrations().map(|config| config.sealing.as_ref())
    }

    fn integrations(&self) -> Option<&crate::credentials::InferenceCredentials> {
        match self {
            Self::Configured(config) => Some(config),
            #[cfg(feature = "fixtures")]
            Self::Fixture(_) => None,
        }
    }
}

// A running call retains execution handles only. Routing and task creation
// stay on the driver.
#[derive(Clone)]
struct Execution {
    deployment: Backend,
    admission: storage::PgAdmission,
    dispatch: storage::PgDispatch,
    account_checks: storage::PgAccountChecks,
    inference_access: storage::PgInferenceAccess,
    proxy_routes: storage::ProxyRoutes,
    provider_objects: storage::PgProviderObjects,
    search: storage::PgSearch,
    leases: storage::PgLeases,
    output_binding: storage::PgOutputBinding,
    settlement: storage::PgSettlement,
    waiting: std::sync::Arc<storage::RedisWaitRoom>,
    shutdown: tokio_util::sync::CancellationToken,
    #[cfg(feature = "fixtures")]
    hold_changes: storage::PgHoldChanges,
    lanes: AdmissionLanes,
    inspection: crate::moderation::Inspection,
}

struct Call {
    object: OnceLock<invoke::objects::Change>,
    audio: Option<tokio::sync::Mutex<mpsc::Receiver<String>>>,
    history: OnceLock<Vec<u8>>,
    execution: Execution,
    plan: Plan,
    input: Input,
    target: Targets<Target>,
    output: mpsc::Sender<Delivery>,
    started: Instant,
    timing: Option<Timing>,
}

pub struct Request<'a> {
    app: &'a std::sync::Arc<Services>,
    pub input: Input,
    pub intent: Intent,
}

impl<'a> Planner for Request<'a> {
    type Route = Route<'a>;
    type Target = Target;
    type Error = Error;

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
        Ok(self
            .app
            .planning
            .catalog
            .declares_model(group, model)
            .await?)
    }

    async fn object(&mut self, invocation: &Invocation) -> Result<Option<Binding>> {
        objects::resolve(
            &self.app.execution.provider_objects,
            self.app.execution.deployment.sealer(),
            invocation,
            &mut self.input,
        )
        .await
    }

    async fn catalog(
        &self,
        group: GroupId,
        model: &str,
        meter: ledger::MeterSpec,
    ) -> Result<Catalog> {
        Ok(self
            .app
            .planning
            .catalog
            .catalog_for(group, model, None, meter)
            .await?)
    }

    fn resolve(
        &self,
        catalog: &mut Catalog,
        operation: &str,
        dedicated: bool,
    ) -> Result<pool::selection::RankedRoutes<Route<'a>>> {
        self.app
            .planning
            .model_routes
            .resolve(catalog, operation, dedicated)
            .map(|(routes, _)| routes)
    }

    async fn selection_context(
        &self,
        model: &str,
        invocation: &Invocation,
        previous: Option<CallId>,
        affinity: Option<&[u8]>,
    ) -> Result<invoke::SelectionContext> {
        Ok(self
            .app
            .planning
            .catalog
            .selection_context(model, invocation, previous, affinity)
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
            return Err(Error::InvalidInput);
        };
        let call = call.get();
        let mut sealed = self
            .app
            .execution
            .dispatch
            .conversation(invocation, call, model)
            .await?;
        let sealing = self
            .app
            .execution
            .deployment
            .sealer()
            .ok_or(Error::Unsatisfied)?;
        let raw = sealing
            .open(&history::context(call, operation, upstream), &mut sealed)
            .map_err(|_| Error::Unsatisfied)?;
        chat.native.prefix = wire::history::restore(raw).map_err(|_| Error::Unavailable)?;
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
            .map_err(|_| Error::Capacity)?;
        let config = app
            .execution
            .deployment
            .integrations()
            .ok_or(Error::Unsatisfied)?;
        let (plan, route) = command.count_plan(&mut self).await?;
        let (provider, platform, protocol, model) = match route {
            Route::Remote {
                provider,
                platform,
                protocol,
                model,
            } if providers::connector::supports_count(protocol, platform, local) => {
                (provider, platform, protocol, model)
            }
            _ => return Err(Error::Unsatisfied),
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
            .map_err(Error::from)?;
        let account = plan.candidate(None).ok_or(Error::Unsatisfied)?;
        if local {
            return request.estimated_input_tokens().ok_or(Error::InvalidInput);
        }
        let (client, tokens, facts) = config
            .credentials(
                &app.execution.inference_access,
                &app.execution.proxy_routes,
                &plan,
                account,
                provider,
            )
            .await?;
        client
            .count_tokens(&tokens, &request, &facts, model)
            .await
            .map_err(|error| match error {
                providers::oauth::Error::Limited => Error::RateLimited,
                _ => Error::Upstream,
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
            execution: self.app.execution.clone(),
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
    ) -> Result<(i64, mpsc::Receiver<Delivery>), DeliveryError> {
        let Self { app, input, intent } = self;
        let started = Instant::now();
        if !input.valid() {
            return Err(Error::InvalidInput.into());
        }
        let capacity = app
            .admission_budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Capacity)?;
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
                    Failure::Selection(error) if error.code == FailureCode::Unsatisfied => {
                        ("no_candidate", error)
                    }
                    Failure::Selection(error) | Failure::Admission(error) => ("admission", error),
                    Failure::Content(error) => ("content", error),
                    Failure::Relay(cause, error) => {
                        (gateway::invoke::relay_error_cause(cause), error)
                    }
                };
                let ms = started.elapsed().as_millis().min(i32::MAX as u128) as i32;
                match services
                    .execution
                    .dispatch
                    .report_error(&audit, cause, ms)
                    .await
                {
                    Ok(Some(rule)) => error.apply_rule(rule.public_status, rule.retry_seconds),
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
            &self.execution.inspection.detectors.moderation_store,
            self.plan.invocation(),
            self.plan.affinity(),
        )
        .await;
    }

    async fn record_retry(&self, lease: Lease, cause: &'static str) {
        let _ = self.execution.dispatch.record_retry(lease, cause).await;
    }

    async fn finish(&self, cmd: Finish) -> Result<(), CommitError<DeliveryError>> {
        self.execution
            .settlement
            .finish_native(
                cmd,
                self.history.get().map(Vec::as_slice),
                self.object.get(),
            )
            .await
            .map_err(|error| match error {
                storage::StorageError::CommitUnknown => {
                    CommitError::Unknown(Error::from(error).into())
                }
                _ => CommitError::Failed(Error::from(error).into()),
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
                let _ = self.execution.settlement.delivered(lease).await;
            }
        };
        tokio::join!(
            deliver,
            self.execution.waiting.wake(lease.account.get()),
            self.execution
                .waiting
                .wake(self.plan.invocation().user.get())
        );
    }
}
