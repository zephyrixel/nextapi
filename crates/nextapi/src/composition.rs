use crate::{config::Config, http, integrations, invoke, lifecycle, moderation, routing};
use api::cli::{Maintenance, MaintenanceAction, Process};
use axum::extract::FromRef;
use std::sync::Arc;
use storage::{PgStorage, RedisWaitRoom, pg::installation::Installation};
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

// A local type permits FromRef for the capability types themselves. Only this
// module can access the complete set of dependencies.
#[derive(Clone)]
pub(crate) struct Services(Arc<Application>);

macro_rules! application {
    ($($(#[$attr:meta])* $field:ident: $ty:ty,)+) => {
        struct Application {
            $($(#[$attr])* $field: $ty,)+
        }

        $(
            $(#[$attr])*
            impl FromRef<Services> for $ty {
                fn from_ref(services: &Services) -> Self {
                    services.0.$field.clone()
                }
            }
        )+
    };
}

macro_rules! substate {
    ($name:ident { $($field:ident: $ty:ty,)+ }) => {
        #[derive(Clone)]
        pub(crate) struct $name {
            $(pub(crate) $field: $ty,)+
        }

        impl axum::extract::FromRef<$crate::Services> for $name {
            fn from_ref(services: &$crate::Services) -> Self {
                Self { $($field: axum::extract::FromRef::from_ref(services),)+ }
            }
        }
    };
}
pub(crate) use substate;

#[derive(Clone)]
pub(crate) struct InflationLimit(pub Arc<Semaphore>);
#[derive(Clone)]
pub(crate) struct Downloads(pub Arc<Semaphore>);
#[derive(Clone)]
pub(crate) struct DetectorLimit(pub Arc<Semaphore>);
#[derive(Clone)]
pub(crate) struct AdmissionBudget(pub Arc<Semaphore>);
#[derive(Clone)]
pub(crate) struct LoginBudget(pub Arc<Semaphore>);

application! {
    presence: storage::PgPresence,
    resets: storage::PgResets,
    search: storage::PgSearch,
    health: storage::PgHealth,
    accounts: storage::PgAccounts,
    control: storage::PgControl,
    dispatch: storage::PgDispatch,
    factors: storage::PgFactors,
    personal_profile: storage::PgPersonalProfile,
    mail_templates: storage::PgMailTemplates,
    affiliate_rules: storage::PgAffiliateRules,
    payouts: storage::PgPayouts,
    announcements: storage::PgAnnouncements,
    voucher_admin: storage::PgVoucherAdmin,
    redemptions: storage::PgRedemptions,
    subscriptions: storage::PgSubscriptions,
    hard_limits: storage::PgHardLimits,
    delegations: storage::PgDelegations,
    member_admin: storage::PgMemberAdmin,
    profile_fields: storage::PgProfileFields,
    promotions: storage::PgPromotions,
    audit: storage::PgAudit,
    catalog: storage::PgCatalog,
    account_bindings: storage::PgAccountBindings,
    checks: runtime::checks::Checks,
    account_egress: storage::PgAccountEgress,
    account_batches: storage::PgAccountBatches,
    candidates: storage::PgCandidates,
    catalog_admin: storage::PgCatalogAdmin,
    pricing: storage::PgPricing,
    proxy_routes: storage::ProxyRoutes,
    resource_inventory: storage::PgResourceInventory,
    routing: storage::PgRouting,
    routing_admin: storage::PgRoutingAdmin,
    tariffs: storage::PgTariffs,
    community: storage::PgCommunity,
    affiliates: storage::PgAffiliates,
    entitlements: storage::PgEntitlements,
    grok: storage::PgGrok,
    ledger: storage::PgLedger,
    members: storage::PgMembers,
    operation_commands: storage::PgOperationCommands,
    monitoring: storage::PgMonitoring,
    user_signals: storage::PgUserSignals,
    traffic_reports: storage::PgTrafficReports,
    reconciliation: storage::PgReconciliation,
    account_reports: storage::PgAccountReports,
    operation_results: storage::PgOperationResults,
    operations: storage::PgOperations,
    metrics: storage::PgMetrics,
    rebuild: storage::PgRebuild,
    telemetry: storage::PgTelemetry,
    signals: storage::PgSignals,
    proxies: storage::PgProxies,
    management: storage::PgManagement,
    governance: storage::PgGovernance,
    moderation_store: storage::PgModeration,
    overview: storage::PgOverview,
    identity: storage::PgIdentity,
    session: api::http::session::Session,
    adjustments: storage::PgAdjustments,
    orders: storage::PgOrders,
    payments: storage::PgPayments,
    refunds: storage::PgRefunds,
    refund_driver: runtime::refunds::Refunds,
    media_jobs: storage::PgMediaJobs,
    image_stores: storage::PgImageStores,
    admission: storage::PgAdmission,
    review: storage::PgReview,
    oauth: storage::PgOAuth,
    mcp: storage::PgMcp,
    usage: storage::PgUsage,
    provider_objects: storage::PgProviderObjects,
    voices: storage::PgVoices,
    inference: invoke::Driver,
    integrations: integrations::Configured,
    waiting: Arc<storage::RedisWaitRoom>,
    model_routes: routing::ModelRoutes,
    origin: String,
    shutdown: CancellationToken,
    tasks: TaskTracker,
    rejections: Arc<http::Rejections>,
    inflating: InflationLimit,
    downloads: Downloads,
    moderation: DetectorLimit,
    inspection: moderation::Inspection,
    detector_probe: moderation::DetectorProbe,
    admission_budget: AdmissionBudget,
    login_budget: LoginBudget,
    #[cfg(feature = "fixtures")]
    simulator: Option<Arc<payments::simulated::Simulated>>,
}

pub(super) async fn run(command: Process) -> Result<(), &'static str> {
    let config = Config::load()?;
    let storage = PgStorage::connect(&config.database)
        .await
        .map_err(|_| "database unavailable")?;
    let installation = &storage.installation;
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
        return crate::bootstrap::initialize(installation).await;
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
    let (services, server) = application(storage, waiting, deployment, origin);
    let listener = TcpListener::bind(config.listen)
        .await
        .map_err(|_| "listen failed")?;
    let routing = group_policy(&services);
    server
        .serve(listener, http::routes(services, routing))
        .await
}

fn group_policy(services: &Services) -> axum::Router<Services> {
    let routes = services.0.model_routes.clone();
    let platform_routes = routes.clone();
    let store = services.0.routing_admin.clone();
    let read = services.0.routing.clone();
    api::http::control::routing::routes(
        services.0.session.clone(),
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
    let PgStorage {
        telemetry,
        installation,
        account_reports,
        ..
    } = PgStorage::connect(&database)
        .await
        .map_err(|_| "database unavailable")?;
    if !matches!(installation.preflight().await, Ok(Installation::Ready)) {
        return Err("incompatible installation");
    }
    match command.action(&args)? {
        MaintenanceAction::ProfitPreview(id) => {
            let group = id.try_into().map_err(|_| "invalid group")?;
            let rows = account_reports
                .cost_report(group)
                .await
                .map_err(|_| "cost report unavailable")?;
            Ok(rows.into())
        }
        MaintenanceAction::CleanupIngress { apply } => {
            let buckets = telemetry
                .expired_ingress(apply)
                .await
                .map_err(|_| "cleanup unavailable")?;
            Ok(serde_json::json!({"applied":apply,"buckets":buckets}))
        }
    }
}

pub(crate) fn application(
    storage: PgStorage,
    waiting: RedisWaitRoom,
    deployment: Deployment,
    origin: String,
) -> (Services, lifecycle::Server) {
    let tasks = TaskTracker::new();
    let shutdown = CancellationToken::new();
    let rejections = Arc::new(http::Rejections::default());
    let downloads = Arc::new(Semaphore::new(4));
    let admission_budget = Arc::new(Semaphore::new(2048));
    let waiting = Arc::new(waiting);
    let (model_routes, backend) = match &deployment {
        Deployment::Integration(config) => (
            routing::ModelRoutes::Integration(config.upstream.oauth.clone()),
            invoke::Backend::Configured(config.upstream.clone()),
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
            let identity = storage.identity.clone();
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
            moderation_store: storage.moderation.clone(),
            moderation: moderation.clone(),
        },
        tasks: tasks.clone(),
    };
    let inference = invoke::Driver::new(invoke::DriverConfig {
        deployment: backend,
        admission: storage.admission.clone(),
        catalog: storage.catalog.clone(),
        dispatch: storage.dispatch.clone(),
        account_checks: storage.account_checks.clone(),
        inference_access: storage.inference_access,
        proxy_routes: storage.proxy_routes.clone(),
        provider_objects: storage.provider_objects.clone(),
        search: storage.search.clone(),
        leases: storage.leases,
        output_binding: storage.output_binding,
        settlement: storage.settlement,
        #[cfg(feature = "fixtures")]
        hold_changes: storage.hold_changes,
        model_routes: model_routes.clone(),
        waiting: waiting.clone(),
        tasks: tasks.clone(),
        shutdown: shutdown.clone(),
        admission_budget: admission_budget.clone(),
        lanes: Default::default(),
        inspection: inspection.clone(),
    });
    let maintenance = runtime::maintenance::Maintenance {
        operations: storage.operations.clone(),
        audit: storage.audit.clone(),
        media_jobs: storage.media_jobs.clone(),
        moderation_store: storage.moderation.clone(),
        telemetry: storage.telemetry.clone(),
        shutdown: shutdown.clone(),
    };
    let report_store = storage.operations.clone();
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
        storage.refunds.clone(),
        integrations.as_ref().map(|config| config.rails.clone()),
        tasks.clone(),
    );
    let checks = runtime::checks::Checks {
        upstream: integrations.as_ref().map(|config| config.upstream.clone()),
        egress: storage.account_egress.clone(),
        routes: storage.proxy_routes.clone(),
        checks: storage.account_checks,
        shutdown: shutdown.clone(),
        tasks: tasks.clone(),
    };
    let services = Services(Arc::new(Application {
        presence: storage.presence,
        resets: storage.resets,
        search: storage.search,
        health: storage.health,
        accounts: storage.accounts,
        control: storage.control,
        dispatch: storage.dispatch,
        factors: storage.factors,
        personal_profile: storage.personal_profile,
        mail_templates: storage.mail_templates,
        affiliate_rules: storage.affiliate_rules,
        payouts: storage.payouts,
        announcements: storage.announcements,
        voucher_admin: storage.voucher_admin,
        redemptions: storage.redemptions,
        subscriptions: storage.subscriptions,
        hard_limits: storage.hard_limits,
        delegations: storage.delegations,
        member_admin: storage.member_admin,
        profile_fields: storage.profile_fields,
        promotions: storage.promotions,
        audit: storage.audit,
        catalog: storage.catalog,
        account_bindings: storage.account_bindings,
        checks,
        account_egress: storage.account_egress,
        account_batches: storage.account_batches,
        candidates: storage.candidates,
        catalog_admin: storage.catalog_admin,
        pricing: storage.pricing,
        proxy_routes: storage.proxy_routes,
        resource_inventory: storage.resource_inventory,
        routing: storage.routing,
        routing_admin: storage.routing_admin,
        tariffs: storage.tariffs,
        community: storage.community,
        affiliates: storage.affiliates,
        entitlements: storage.entitlements,
        grok: storage.grok,
        ledger: storage.ledger,
        members: storage.members,
        operation_commands: storage.operation_commands,
        monitoring: storage.monitoring,
        user_signals: storage.user_signals,
        traffic_reports: storage.traffic_reports,
        reconciliation: storage.reconciliation,
        account_reports: storage.account_reports,
        operation_results: storage.operation_results,
        operations: storage.operations,
        metrics: storage.metrics,
        rebuild: storage.rebuild,
        telemetry: storage.telemetry,
        signals: storage.signals,
        proxies: storage.proxies,
        management: storage.management,
        governance: storage.governance,
        moderation_store: storage.moderation,
        overview: storage.overview,
        identity: storage.identity,
        session,
        adjustments: storage.adjustments,
        orders: storage.orders,
        payments: storage.payments,
        refunds: storage.refunds,
        refund_driver,
        media_jobs: storage.media_jobs,
        image_stores: storage.image_stores,
        admission: storage.admission,
        review: storage.review,
        oauth: storage.oauth,
        mcp: storage.mcp,
        usage: storage.usage,
        provider_objects: storage.provider_objects,
        voices: storage.voices,
        inference,
        waiting: waiting.clone(),
        model_routes,
        integrations: integrations.clone(),
        origin,
        shutdown: shutdown.clone(),
        tasks: tasks.clone(),
        rejections,
        inflating: InflationLimit(Arc::new(Semaphore::new(32))),
        downloads: Downloads(downloads.clone()),
        login_budget: LoginBudget(Arc::new(Semaphore::new(4))),
        moderation: DetectorLimit(moderation),
        detector_probe: moderation::DetectorProbe {
            detectors: inspection.detectors.clone(),
            waiting: waiting.clone(),
        },
        inspection,
        admission_budget: AdmissionBudget(admission_budget),
        #[cfg(feature = "fixtures")]
        simulator,
    }));
    let external = integrations.map(|config| lifecycle::External {
        media: runtime::media::Runtime {
            config: config.upstream.clone(),
            jobs: FromRef::from_ref(&services),
            routes: FromRef::from_ref(&services),
            downloads,
            shutdown: shutdown.clone(),
        },
        checks: FromRef::from_ref(&services),
        refunds: FromRef::from_ref(&services),
        accounts: FromRef::from_ref(&services),
        presence: FromRef::from_ref(&services),
        config,
    });
    let server = lifecycle::Server {
        tasks,
        shutdown,
        maintenance,
        external,
        recovery: storage.recovery,
        dispatch: FromRef::from_ref(&services),
        signals: FromRef::from_ref(&services),
    };
    (services, server)
}
