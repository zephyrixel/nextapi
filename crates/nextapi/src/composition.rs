use crate::{config::Config, http, integrations, invoke, lifecycle, moderation, routing};
use api::cli::{Maintenance, MaintenanceAction, Process};
use std::sync::Arc;
use storage::{PgPools, RedisWaitRoom, pg::installation::Installation};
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

#[derive(Clone)]
pub(crate) struct Downloads(pub Arc<Semaphore>);
#[derive(Clone)]
pub(crate) struct DetectorLimit(pub Arc<Semaphore>);
#[derive(Clone)]
pub(crate) struct AdmissionBudget(pub Arc<Semaphore>);
#[derive(Clone)]
pub(crate) struct LoginBudget(pub Arc<Semaphore>);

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

fn group_policy(
    db: &PgPools,
    session: api::http::session::Session,
    routes: routing::ModelRoutes,
) -> axum::Router {
    let platform_routes = routes.clone();
    let store = db.routing_admin();
    let read = db.routing();
    api::http::control::routing::routes(
        session,
        move |name| platform_routes.supports_platform(name),
        move |platform, alias| routes.model(platform, alias).is_some(),
        move |actor, write, group, revision, policy| {
            let store = store.clone();
            async move {
                store
                    .publish_routes(&actor, write, group, revision, policy)
                    .await?;
                Ok(())
            }
        },
        move |group| {
            let read = read.clone();
            async move {
                let group = group
                    .try_into()
                    .map_err(|_| application::write::Failure::Missing)?;
                Ok(read.group_policy(group).await?)
            }
        },
    )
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
    let rejections = Arc::new(http::Rejections::default());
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
    let inference = invoke::Driver::new(invoke::DriverConfig {
        deployment: backend,
        admission: storage.admission(),
        catalog: storage.catalog(),
        dispatch: storage.dispatch(),
        account_checks: storage.account_checks(),
        inference_access: storage.inference_access(),
        proxy_routes: storage.proxy_routes(),
        provider_objects: storage.provider_objects(),
        search: storage.search(),
        leases: storage.leases(),
        output_binding: storage.output_binding(),
        settlement: storage.settlement(),
        #[cfg(feature = "fixtures")]
        hold_changes: storage.hold_changes(),
        model_routes: model_routes.clone(),
        waiting: waiting.clone(),
        tasks: tasks.clone(),
        shutdown: shutdown.clone(),
        admission_budget: admission_budget.clone(),
        lanes: Default::default(),
        inspection: inspection.clone(),
    });
    let maintenance = runtime::maintenance::Maintenance {
        operations: storage.operations(),
        audit: storage.audit(),
        media_jobs: storage.media_jobs(),
        moderation_store: storage.moderation(),
        telemetry: storage.telemetry(),
        shutdown: shutdown.clone(),
    };
    let report_store = storage.operations();
    let reports = integrations.clone();
    let rejection_counts = rejections.clone();
    let maintenance = Box::pin(runtime::maintenance::maintain(
        maintenance,
        move || rejection_counts.snapshot(),
        api::http::request_log::update,
        async move || {
            if let Some(mailer) = reports.as_ref().and_then(|config| config.email.as_ref()) {
                report_store.schedule_reports().await.map_err(|_| ())?;
                mailer
                    .deliver_notices(&report_store)
                    .await
                    .map_err(|_| ())?;
            }
            Ok(())
        },
    ));
    let refund_driver = runtime::refunds::Refunds::new(
        storage.refunds(),
        integrations.as_ref().map(|config| config.rails.clone()),
        tasks.clone(),
    );
    let checks = runtime::checks::Checks {
        clients: integrations
            .as_ref()
            .map(|config| runtime::checks::Clients {
                connections: config.connections.clone(),
                sealing: config.sealing.clone(),
            }),
        egress: storage.account_egress(),
        routes: storage.proxy_routes(),
        checks: storage.account_checks(),
        shutdown: shutdown.clone(),
        tasks: tasks.clone(),
    };
    let publication = routing::pricing::Publication {
        catalog: storage.catalog(),
        models: model_routes.clone(),
        prices: storage.pricing(),
    };
    let previews = routing::pricing::Previews {
        catalog: storage.catalog(),
        models: model_routes.clone(),
        tariffs: storage.tariffs(),
    };
    let bound_control = group_policy(storage, session.clone(), model_routes.clone())
        .merge(api::http::control::pricing::routes(
            move |write, price| {
                let publication = publication.clone();
                async move { publication.publish(write, price).await }
            },
            move |request| {
                let previews = previews.clone();
                async move { previews.preview(request).await }
            },
        ))
        .merge(api::http::control::tariffs::routes(
            {
                let tariffs = storage.tariffs();
                move |group| {
                    let tariffs = tariffs.clone();
                    async move { tariffs.tariff(group).await.map_err(Into::into) }
                }
            },
            {
                let pricing = storage.pricing();
                move |write, group, revision, policy| {
                    let pricing = pricing.clone();
                    async move {
                        pricing
                            .save_tariff(write, group, revision, policy)
                            .await
                            .map_err(Into::into)
                    }
                }
            },
        ));
    let router = http::routes(
        storage,
        http::Runtime {
            integrations: integrations.clone(),
            checks: checks.clone(),
            refund_driver: refund_driver.clone(),
            inference,
            waiting: waiting.clone(),
            model_routes,
            origin,
            shutdown: shutdown.clone(),
            tasks: tasks.clone(),
            rejections,
            downloads: Downloads(downloads.clone()),
            moderation: DetectorLimit(moderation),
            detector_probe: moderation::DetectorProbe {
                detectors: inspection.detectors.clone(),
                waiting,
            },
            inspection,
            admission_budget: AdmissionBudget(admission_budget),
            #[cfg(feature = "fixtures")]
            simulator,
        },
        session,
        bound_control,
    );
    let external = integrations.map(|config| lifecycle::External {
        media: runtime::media::Runtime {
            config: config.connections.clone(),
            sealing: config.sealing.clone(),
            jobs: storage.media_jobs(),
            routes: storage.proxy_routes(),
            downloads,
            shutdown: shutdown.clone(),
        },
        checks,
        refunds: refund_driver,
        accounts: storage.accounts(),
        presence: storage.presence(),
        config,
    });
    let server = lifecycle::Server {
        tasks,
        shutdown,
        maintenance,
        external,
        recovery: storage.recovery(),
        dispatch: storage.dispatch(),
        signals: storage.signals(),
    };
    (router, server)
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        extract::ConnectInfo,
        http::{Request, StatusCode},
    };
    use std::net::SocketAddr;
    use tower::ServiceExt;

    #[tokio::test]
    #[ignore = "requires isolated PostgreSQL and Redis"]
    async fn assembled_router_preserves_methods_and_boundaries()
    -> Result<(), Box<dyn std::error::Error>> {
        let postgres = std::env::var("M0_PG_PORT")?;
        let redis = std::env::var("M0_REDIS_PORT")?;
        let db = PgPools::connect(&format!(
            "postgresql://postgres@127.0.0.1:{postgres}/postgres"
        ))
        .await?;
        let waiting = RedisWaitRoom::connect(&format!("redis://127.0.0.1:{redis}")).await?;
        let deployment = Deployment::Fixtures {
            models: providers::simulated::SimulatedConnector::local("127.0.0.1:0".parse()?)?,
            rail: Arc::new(payments::simulated::Simulated::new(&[1; 32])),
        };
        let origin = "http://127.0.0.1:8080";
        let (router, _) = application(&db, waiting, deployment, origin.into());
        let peer: SocketAddr = "127.0.0.1:40000".parse()?;
        use StatusCode as Status;
        for (method, path, source, expected) in [
            ("GET", "/health/ready", origin, Status::OK),
            ("GET", "/api/v2/public/protocol", origin, Status::OK),
            ("GET", "/api/v2/admin/users", origin, Status::UNAUTHORIZED),
            ("POST", "/api/v2/admin/users", origin, Status::UNAUTHORIZED),
            (
                "POST",
                "/api/v2/admin/users",
                "https://other.invalid",
                Status::FORBIDDEN,
            ),
            ("GET", "/v1beta/models/model", origin, Status::UNAUTHORIZED),
            ("POST", "/v1beta/models/model", origin, Status::UNAUTHORIZED),
            (
                "POST",
                "/antigravity/v1beta/models/model",
                origin,
                Status::UNAUTHORIZED,
            ),
            (
                "POST",
                "/backend-api/codex/responses",
                origin,
                Status::UNAUTHORIZED,
            ),
            ("GET", "/v1/files/1", origin, Status::UNAUTHORIZED),
            ("DELETE", "/v1/files/1", origin, Status::UNAUTHORIZED),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("origin", source)
                .extension(ConnectInfo(peer))
                .body(Body::empty())?;
            let response = router.clone().oneshot(request).await?;
            assert_eq!(response.status(), expected, "{method} {path}");
            assert!(response.headers().contains_key("x-request-id"));
        }
        Ok(())
    }
}
