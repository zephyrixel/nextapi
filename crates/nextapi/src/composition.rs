use crate::{config::Config, integrations, invoke, lifecycle, moderation, routing};
use api::cli::{Maintenance, MaintenanceAction, Process};
use std::sync::Arc;
use storage::{Installation, PgPools, RedisWaitRoom};
use tokio::{net::TcpListener, sync::Semaphore};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub(crate) enum Deployment {
    Integration(Arc<integrations::Integrations>),
    #[cfg(feature = "fixtures")]
    Fixtures {
        models: providers::simulated::SimulatedConnector,
        rail: Arc<payments::simulated::Simulated>,
    },
}

mod commerce;
mod identity;
mod mcp;
mod operations;
mod resources;
mod traffic;
mod transport;

pub(super) async fn run(command: Process) -> Result<(), &'static str> {
    let config = Config::load()?;
    let storage = PgPools::connect(&config.database)
        .await
        .map_err(|_| "database unavailable")?;
    let installation = storage.installation();
    let waiting = RedisWaitRoom::connect(&config.redis)
        .await
        .map_err(|_| "wait service unavailable")?;
    if command != Process::Serve {
        waiting
            .ping()
            .await
            .map_err(|_| "wait service unavailable")?;
    }
    if command == Process::Init {
        installation
            .migrate()
            .await
            .map_err(|_| "migration failed")?;
    }
    let state = installation
        .preflight()
        .await
        .map_err(|_| "unrecognized installation")?;
    if command == Process::Preflight {
        let status = match state {
            Installation::Empty => "empty",
            Installation::NeedsInit => "init required",
            Installation::Ready => "initialized",
            Installation::Incompatible => "incompatible schema",
        };
        println!("{status}");
        return Ok(());
    }
    if matches!(state, Installation::Incompatible) {
        return Err("incompatible schema");
    }
    let installed = matches!(state, Installation::Ready);
    if command == Process::Init {
        if installed {
            println!("already initialized");
            return Ok(());
        }
        return crate::bootstrap::initialize(&installation).await;
    }
    if !installed {
        return Err("run init before serving");
    }
    let deployment = match config.integrations {
        Some(config) => Deployment::Integration(std::sync::Arc::new(config)),
        #[cfg(feature = "fixtures")]
        None => {
            let address = match config.model {
                Some(address) => address,
                None => api::http::fixtures::model().await?,
            };
            Deployment::Fixtures {
                models: providers::simulated::SimulatedConnector::local(address)?,
                rail: Arc::new(payments::simulated::Simulated::new(
                    &installation
                        .rail_material()
                        .await
                        .map_err(|_| "run init before serving")?,
                )),
            }
        }
        #[cfg(not(feature = "fixtures"))]
        None => return Err("integration configuration required"),
    };
    let origin = match &deployment {
        Deployment::Integration(config) => config.origin.clone(),
        #[cfg(feature = "fixtures")]
        Deployment::Fixtures { .. } => format!("http://{}", config.listen),
    };
    let (router, server) = application(&storage, waiting, deployment, origin);
    let listener = TcpListener::bind(config.listen)
        .await
        .map_err(|_| "listen failed")?;
    server.serve(listener, router).await
}

pub(super) async fn maintenance(
    command: Maintenance,
    args: Vec<String>,
) -> Result<serde_json::Value, &'static str> {
    let database = std::env::var("NEXTAPI_DATABASE").map_err(|_| "missing database")?;
    let db = PgPools::connect(&database)
        .await
        .map_err(|_| "database unavailable")?;
    if !matches!(db.installation().preflight().await, Ok(Installation::Ready)) {
        return Err("incompatible installation");
    }
    match command.action(&args)? {
        MaintenanceAction::ProfitPreview(id) => {
            let group = id.try_into().map_err(|_| "invalid group")?;
            let rows = db
                .account_reports()
                .cost_report(group)
                .await
                .map_err(|_| "cost report unavailable")?;
            Ok(rows.into())
        }
        MaintenanceAction::CleanupIngress { apply } => {
            let buckets = db
                .telemetry()
                .expired_ingress(apply)
                .await
                .map_err(|_| "cleanup unavailable")?;
            Ok(serde_json::json!({"applied":apply,"buckets":buckets}))
        }
    }
}

pub(crate) fn application(
    storage: &PgPools,
    waiting: RedisWaitRoom,
    deployment: Deployment,
    origin: String,
) -> (axum::Router, lifecycle::Server) {
    let tasks = TaskTracker::new();
    let shutdown = CancellationToken::new();
    let rejections = Arc::new(api::http::boundary::Rejections::default());
    let downloads = Arc::new(Semaphore::new(4));
    let admission_budget = Arc::new(Semaphore::new(2048));
    let waiting = Arc::new(waiting);
    let (model_routes, backend) = match &deployment {
        Deployment::Integration(config) => (
            routing::ModelRoutes::Integration(config.connections.oauth.clone()),
            invoke::Backend::Configured(config.inference_credentials.clone()),
        ),
        #[cfg(feature = "fixtures")]
        Deployment::Fixtures { models, .. } => (
            routing::ModelRoutes::Fixtures,
            invoke::Backend::Fixture(models.clone()),
        ),
    };
    let integrations = match &deployment {
        Deployment::Integration(config) => Some(config.clone()),
        #[cfg(feature = "fixtures")]
        Deployment::Fixtures { .. } => None,
    };
    #[cfg(feature = "fixtures")]
    let simulator = match &deployment {
        Deployment::Integration(_) => None,
        Deployment::Fixtures { rail, .. } => Some(rail.clone()),
    };
    let policy = access::session::ConsolePolicy {
        admin_only: integrations
            .as_ref()
            .is_some_and(|cfg| cfg.publication.admin_only),
        exempt_admin_control: integrations
            .as_ref()
            .is_some_and(|cfg| cfg.exempt_admin_control),
    };
    let session = api::http::session::Session::new(
        {
            let identity = storage.identity();
            move |digest| {
                let identity = identity.clone();
                async move { identity.load(&digest).await.map_err(Into::into) }
            }
        },
        {
            let waiting = waiting.clone();
            move |category, subject, limit| {
                let waiting = waiting.clone();
                async move {
                    waiting
                        .throttle_subject(category, subject, limit)
                        .await
                        .map_err(Into::into)
                }
            }
        },
        policy,
    );
    let moderation = moderation::queue();
    let inspection = moderation::Inspection {
        detectors: moderation::Detectors {
            integrations: integrations.as_ref().map(|cfg| cfg.screening.clone()),
            moderation_store: storage.moderation(),
            moderation: moderation.clone(),
        },
        tasks: tasks.clone(),
    };
    let inference = invoke::Driver::new(
        invoke::Planning {
            catalog: storage.catalog(),
            model_routes: model_routes.clone(),
        },
        invoke::Admission {
            store: storage.admission(),
            waiting: waiting.clone(),
            lanes: Default::default(),
            inspection: inspection.clone(),
            leases: storage.leases(),
            shutdown: shutdown.clone(),
        },
        invoke::Relay {
            deployment: backend,
            inference_access: storage.inference_access(),
            proxy_routes: storage.proxy_routes(),
            account_checks: storage.account_checks(),
            provider_objects: storage.provider_objects(),
            search: storage.search(),
        },
        invoke::CallRecords {
            dispatch: storage.dispatch(),
            output_binding: storage.output_binding(),
            settlement: storage.settlement(),
            #[cfg(feature = "fixtures")]
            hold_changes: storage.hold_changes(),
        },
        tasks.clone(),
        admission_budget.clone(),
    );
    let maintenance = runtime::maintenance::Maintenance {
        operations: storage.operations(),
        audit: storage.audit(),
        media_jobs: storage.media_jobs(),
        moderation_store: storage.moderation(),
        telemetry: storage.telemetry(),
        shutdown: shutdown.clone(),
    };
    let rejection_counts = rejections.clone();
    let mut workers: Vec<lifecycle::Worker> = vec![
        Box::pin(runtime::maintenance::maintain(
            maintenance,
            move || rejection_counts.snapshot(),
            api::http::request_log::update,
        )),
        Box::pin(runtime::maintenance::refresh(
            storage.dispatch(),
            storage.signals(),
            shutdown.clone(),
        )),
    ];
    let refund_driver = runtime::refunds::Refunds::new(
        storage.refunds(),
        integrations.as_ref().map(|config| config.rails.clone()),
        tasks.clone(),
    );
    let checks = runtime::checks::Checks {
        clients: integrations
            .as_ref()
            .map(|config| runtime::upstream::Transport {
                connections: config.connections.clone(),
                sealing: config.sealing.clone(),
            }),
        egress: storage.account_egress(),
        routes: storage.proxy_routes(),
        checks: storage.account_checks(),
        shutdown: shutdown.clone(),
        tasks: tasks.clone(),
    };

    let config = integrations.as_deref();
    let (boundary, readiness) =
        transport::bind_boundary(storage, waiting.clone(), config, &origin, shutdown.clone());
    let verification = runtime::identity::factors::Verification {
        factors: storage.factors(),
        sealing: config.map(|cfg| cfg.sealing.clone()),
        waiting: waiting.clone(),
    };
    let authorization = runtime::checks::Authorization {
        bindings: storage.account_bindings(),
        egress: storage.account_egress(),
        proxies: storage.proxy_routes(),
    };
    let discovery = routing::Discovery {
        catalog: storage.catalog(),
        routes: model_routes.clone(),
    };
    let launch = runtime::media::admission::MediaLaunch {
        outbound: runtime::media::admission::MediaClient {
            transport: checks.clients.clone(),
            proxy_routes: storage.proxy_routes(),
        },
        catalog: storage.catalog(),
        admission_budget: admission_budget.clone(),
        media_jobs: storage.media_jobs(),
        screening: inspection.clone(),
        downloads: downloads.clone(),
    };
    let (calls, images) = traffic::bind_calls(
        storage,
        waiting.clone(),
        inference,
        discovery.clone(),
        launch,
        boundary.inflating.clone(),
        shutdown.clone(),
    );
    let (notices, orders) = commerce::bind_payments(
        storage,
        config,
        &origin,
        refund_driver.clone(),
        #[cfg(feature = "fixtures")]
        simulator,
    );
    let metrics = api::http::control::metrics::LiveMetrics {
        origin: config.map(|cfg| cfg.origin.clone()),
        budget: admission_budget,
        shutdown: shutdown.clone(),
    };
    let control = identity::bind_identity(
        storage,
        config,
        &origin,
        waiting.clone(),
        verification.clone(),
        authorization.clone(),
    )
    .merge(resources::bind_resources(
        storage,
        checks.clone(),
        authorization,
        verification,
        discovery,
        waiting.clone(),
    ))
    .merge(resources::bind_pricing(storage, model_routes.clone()))
    .merge(operations::bind_operations(
        storage,
        config,
        &origin,
        model_routes.clone(),
        waiting.clone(),
        inspection.detectors,
        metrics,
    ))
    .merge(api::http::health::ingress_route(
        readiness.clone(),
        rejections.clone(),
    ))
    .merge(orders)
    .merge(images);
    let tools = mcp::bind_tools(
        storage,
        origin,
        policy.admin_only,
        shutdown.clone(),
        model_routes,
        waiting,
    );
    let router = api::http::router(
        calls.merge(tools).merge(notices),
        control,
        session,
        boundary,
        readiness,
        rejections,
    );
    let media = integrations.map(|config| {
        workers.push(Box::pin(checks.maintain()));
        workers.push(Box::pin(refund_driver.maintain(shutdown.clone())));
        if let Some(email) = &config.email {
            workers.push(Box::pin(email.delivery.clone().deliver(
                storage.accounts(),
                storage.presence(),
                config.sealing.clone(),
                config.origin.clone(),
                shutdown.clone(),
            )));
            workers.push(Box::pin(
                email
                    .delivery
                    .clone()
                    .reports(storage.operations(), shutdown.clone()),
            ));
        }
        runtime::media::Runtime {
            config: config.connections.clone(),
            sealing: config.sealing.clone(),
            jobs: storage.media_jobs(),
            routes: storage.proxy_routes(),
            downloads,
            shutdown: shutdown.clone(),
        }
    });
    let server = lifecycle::Server {
        tasks,
        shutdown,
        workers,
        media,
        recovery: storage.recovery(),
    };
    (router, server)
}

fn wake_account(waiting: Arc<storage::RedisWaitRoom>) -> application::catalog::WakeAccount {
    Arc::new(move |account| {
        let waiting = waiting.clone();
        Box::pin(async move { waiting.wake(account).await })
    })
}

#[cfg(all(test, feature = "fixtures"))]
mod tests;
