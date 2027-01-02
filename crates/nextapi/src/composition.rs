use crate::{
    config::{Config, Deployment},
    lifecycle::{self, Worker},
};
use api::{
    cli::{self, Maintenance, MaintenanceAction, Process},
    http::bind,
};
use application::installation::Installation;
use runtime::{invoke, moderation, routing};
use std::sync::Arc;
use storage::{PgPools, RedisWaitRoom};
use tokio::{net::TcpListener, sync::Semaphore};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

mod commerce;
mod identity;
mod mcp;
mod operations;
mod resources;
mod traffic;
mod transport;

async fn database(endpoint: &str) -> Result<PgPools, &'static str> {
    PgPools::connect(endpoint)
        .await
        .map_err(|_| cli::DATABASE_UNAVAILABLE)
}

pub(super) async fn run(command: Process) -> Result<(), &'static str> {
    let config = Config::load()?;
    let storage = database(&config.database).await?;
    let installation = storage.installation();
    let waiting = RedisWaitRoom::connect(&config.redis)
        .await
        .map_err(|_| cli::WAIT_UNAVAILABLE)?;
    if command != Process::Serve {
        waiting.ping().await.map_err(|_| cli::WAIT_UNAVAILABLE)?;
    }
    if command == Process::Init {
        installation
            .migrate()
            .await
            .map_err(|_| cli::MIGRATION_FAILED)?;
    }
    let state = installation
        .preflight()
        .await
        .map_err(|_| cli::UNKNOWN_INSTALLATION)?;
    match (command, state) {
        (Process::Preflight, _) => cli::print_preflight(state),
        (_, Installation::Incompatible) => return Err(cli::preflight(state)),
        (Process::Init, Installation::Ready) => cli::initialization(false),
        (Process::Init, _) => {
            let users = cli::local_users(runtime::credentials::hash)?;
            let installed = installation
                .initialize(&users)
                .await
                .map_err(|_| cli::INIT_FAILED)?;
            cli::initialization(installed);
        }
        (Process::Serve, Installation::Ready) => {
            let (router, server) =
                application(&storage, waiting, config.deployment, config.listen).await?;
            let listener = TcpListener::bind(config.listen)
                .await
                .map_err(|_| cli::LISTEN_FAILED)?;
            return server.serve(listener, router).await;
        }
        (Process::Serve, _) => return Err(cli::INIT_REQUIRED),
    }
    Ok(())
}

pub(super) async fn maintenance(
    command: Maintenance,
    args: Vec<String>,
) -> Result<(), &'static str> {
    let endpoint = std::env::var("NEXTAPI_DATABASE").map_err(|_| cli::DATABASE_MISSING)?;
    let db = database(&endpoint).await?;
    if !matches!(db.installation().preflight().await, Ok(Installation::Ready)) {
        return Err(cli::INCOMPATIBLE);
    }
    match command.action(&args)? {
        MaintenanceAction::ProfitPreview(group) => {
            cli::profit_preview(db.account_reports().cost_report(group).await)
        }
        MaintenanceAction::CleanupIngress { apply } => {
            cli::cleanup_ingress(apply, db.telemetry().expired_ingress(apply).await)
        }
    }
}

async fn application(
    storage: &PgPools,
    waiting: RedisWaitRoom,
    deployment: Deployment,
    _listen: std::net::SocketAddr,
) -> Result<(axum::Router, lifecycle::Server), &'static str> {
    let tasks = TaskTracker::new();
    let shutdown = CancellationToken::new();
    let waiting = Arc::new(waiting);
    let rejections = Arc::new(api::http::boundary::Rejections::default());
    let downloads = Arc::new(Semaphore::new(4));
    let admission_budget = Arc::new(Semaphore::new(2048));
    let mut workers = local_workers(
        storage,
        waiting.clone(),
        rejections.clone(),
        shutdown.clone(),
    );
    #[cfg(feature = "fixtures")]
    let mut simulator = None;
    let (config, model_routes, backend, origin) = match deployment {
        Deployment::Integration(config) => {
            let models =
                routing::ModelRoutes::Integration(config.transport.connections.oauth.clone());
            let backend = invoke::Backend::Configured(config.credentials.clone());
            let origin = config.federation.origin.clone();
            (Some(*config), models, backend, origin)
        }
        #[cfg(feature = "fixtures")]
        Deployment::Fixtures(model) => {
            let address = match model {
                Some(address) => address,
                None => {
                    let (address, worker) = lifecycle::model(shutdown.clone()).await?;
                    workers.push(worker);
                    address
                }
            };
            let material = storage
                .installation()
                .rail_material()
                .await
                .map_err(|_| cli::INIT_REQUIRED)?;
            simulator = Some(Arc::new(payments::simulated::Simulated::new(&material)));
            let client = providers::simulated::SimulatedConnector::local(address)?;
            (
                None,
                routing::ModelRoutes::Fixtures,
                invoke::Backend::Fixture(client),
                format!("http://{_listen}"),
            )
        }
    };
    let integration = config.is_some();
    let config = config.as_ref();
    let mail = config.and_then(|cfg| cfg.email.as_ref());
    let policy = access::session::ConsolePolicy {
        admin_only: config.is_some_and(|cfg| cfg.publication.admin_only),
        exempt_admin_control: config.is_some_and(|cfg| cfg.exempt_admin_control),
    };
    let session = api::http::session::Session {
        load: bind(storage.identity(), |identity, digest: Vec<u8>| async move {
            identity.load(&digest).await
        }),
        throttle: bind(
            waiting.clone(),
            |waiting, (category, subject, limit)| async move {
                waiting.throttle_subject(category, subject, limit).await
            },
        ),
        policy,
    };
    let inspection = moderation::Inspection {
        detectors: moderation::Detectors::new(
            config.map(|cfg| cfg.screening.clone()),
            storage.moderation(),
        ),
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
    let refund_driver = runtime::refunds::Refunds::new(
        storage.refunds(),
        config.map(|cfg| cfg.rails.clone()),
        tasks.clone(),
    );
    let checks = runtime::checks::Checks {
        clients: config.map(|cfg| cfg.transport.clone()),
        egress: storage.account_egress(),
        routes: storage.proxy_routes(),
        checks: storage.account_checks(),
        shutdown: shutdown.clone(),
        tasks: tasks.clone(),
    };

    let (boundary, readiness) = transport::bind_boundary(
        storage,
        waiting.clone(),
        integration,
        config.and_then(|cfg| cfg.protocol.clone()),
        config.and_then(|cfg| cfg.trusted_proxy),
        &origin,
        shutdown.clone(),
    );
    let verification = runtime::identity::factors::Verification {
        factors: storage.factors(),
        sealing: config.map(|cfg| cfg.transport.sealing.clone()),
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
        tasks: tasks.clone(),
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
        config.map(|cfg| runtime::checkout::Channel {
            rails: cfg.rails.clone(),
            sealing: cfg.transport.sealing.clone(),
        }),
        config.map(|cfg| cfg.options.clone()),
        &origin,
        refund_driver.clone(),
        tasks.clone(),
        #[cfg(feature = "fixtures")]
        simulator,
    );
    let metrics = api::http::control::metrics::LiveMetrics {
        origin: integration.then(|| origin.clone()),
        tasks: tasks.clone(),
        budget: admission_budget,
        shutdown: shutdown.clone(),
    };
    let sensitive = bind(
        verification.clone(),
        |verification, (id, code): (i64, Option<String>)| async move {
            verification.sensitive(id, code.as_deref()).await
        },
    );
    let control = identity::bind_identity(
        storage,
        config.map(|cfg| cfg.federation.clone()),
        mail,
        &origin,
        verification,
        sensitive.clone(),
        authorization.clone(),
    )
    .merge(resources::bind_resources(
        storage,
        checks.clone(),
        authorization,
        sensitive,
        discovery,
        waiting.clone(),
    ))
    .merge(resources::bind_pricing(storage, model_routes.clone()))
    .merge(operations::bind_operations(
        storage,
        operations::Publication {
            site: config.map(|cfg| cfg.publication.clone()),
            registration_open: config.is_some_and(|cfg| cfg.options.signup.is_some()),
            compliance_notice: config.and_then(|cfg| cfg.compliance_notice.clone()),
            submission: mail.and_then(|m| m.smtp.clone()),
            mail_enabled: mail.is_some(),
        },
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
        origin.clone(),
        policy.admin_only,
        shutdown.clone(),
        model_routes,
        session.throttle.clone(),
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
    if let Some(config) = config {
        workers.push(Worker::new("account checks", checks.maintain()));
        workers.push(Worker::new(
            "refund scan",
            refund_driver.maintain(shutdown.clone()),
        ));
        if let Some(email) = mail {
            workers.push(Worker::new(
                "mail delivery",
                email.delivery.clone().deliver(
                    storage.accounts(),
                    storage.presence(),
                    config.transport.sealing.clone(),
                    origin,
                    shutdown.clone(),
                ),
            ));
            workers.push(Worker::new(
                "operational reports",
                email
                    .delivery
                    .clone()
                    .reports(storage.operations(), shutdown.clone()),
            ));
        }
        let media = runtime::media::Runtime {
            config: config.transport.connections.clone(),
            sealing: config.transport.sealing.clone(),
            jobs: storage.media_jobs(),
            routes: storage.proxy_routes(),
            downloads,
            shutdown: shutdown.clone(),
        };
        workers.extend(media.workers().map(|(name, run)| Worker::new(name, run)));
    }
    let server = lifecycle::Server {
        tasks,
        shutdown,
        workers,
        integration,
        recovery: storage.recovery(),
    };
    Ok((router, server))
}

fn local_workers(
    storage: &PgPools,
    waiting: Arc<RedisWaitRoom>,
    rejections: Arc<api::http::boundary::Rejections>,
    shutdown: CancellationToken,
) -> Vec<Worker> {
    let subscription = shutdown.clone();
    let maintenance = runtime::maintenance::Maintenance {
        operations: storage.operations(),
        audit: storage.audit(),
        media_jobs: storage.media_jobs(),
        moderation_store: storage.moderation(),
        telemetry: storage.telemetry(),
        shutdown: shutdown.clone(),
    };
    vec![
        Worker::new("Redis subscription", async move {
            tokio::select! {
                _ = subscription.cancelled() => (),
                _ = waiting.disconnected() => (),
            }
        }),
        Worker::new(
            "maintenance",
            runtime::maintenance::maintain(
                maintenance,
                move || rejections.snapshot(),
                api::http::request_log::update,
            ),
        ),
        Worker::new(
            "candidate refresh",
            runtime::maintenance::refresh(storage.dispatch(), storage.signals(), shutdown),
        ),
    ]
}

fn wake_account(waiting: Arc<storage::RedisWaitRoom>) -> application::catalog::WakeAccount {
    Arc::new(move |account| {
        let waiting = waiting.clone();
        Box::pin(async move { waiting.wake(account).await })
    })
}

#[cfg(all(test, feature = "fixtures"))]
mod tests;
