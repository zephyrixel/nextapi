mod releases;

use crate::{config::Config, *};
use storage::{PgStorage, pg::identity::Installation};
use tokio::net::TcpListener;

pub async fn run() -> Result<(), &'static str> {
    let mut args = std::env::args().skip(1);
    let command = args
        .next()
        .ok_or("expected version, releases, preflight, init, serve or export-contract")?;
    if matches!(command.as_str(), "profit-preview" | "cleanup-ingress") {
        return maintenance(&command, args.collect()).await;
    }
    if command == "releases" {
        return releases::check(args.collect());
    }
    if args.next().is_some() {
        return Err("unexpected arguments");
    }
    match command.as_str() {
        "version" => return releases::version(),
        "export-contract" => {
            println!(
                "{}",
                http::contract()
                    .to_json()
                    .map_err(|_| "contract export failed")?
            );
            return Ok(());
        }
        "preflight" | "init" | "serve" => {}
        _ => return Err("unrecognized command"),
    }
    let config = Config::load()?;
    let storage = PgStorage::connect(&config.database)
        .await
        .map_err(|_| "database unavailable")?;
    let identity = &storage.identity;
    let waiting = RedisWaitRoom::connect(&config.redis)
        .await
        .map_err(|_| "wait service unavailable")?;
    if command != "serve" {
        waiting
            .ping()
            .await
            .map_err(|_| "wait service unavailable")?;
    }
    if command == "init" {
        identity.migrate().await.map_err(|_| "migration failed")?;
    }
    let state = identity
        .preflight()
        .await
        .map_err(|_| "unrecognized installation")?;
    if command == "preflight" {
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
    if command == "init" {
        if installed {
            println!("already initialized");
            return Ok(());
        }
        return bootstrap::initialize(identity).await;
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
                None => adapters::model().await?,
            };
            Deployment::Fixtures {
                models: providers::simulated::SimulatedConnector::local(address)?,
                rail: Box::new(payments::simulated::Simulated::new(
                    &identity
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
    let app = application(storage, waiting, deployment, origin);
    let listener = TcpListener::bind(config.listen)
        .await
        .map_err(|_| "listen failed")?;
    workers::serve(app, listener).await
}

pub(crate) fn application(
    storage: PgStorage,
    waiting: RedisWaitRoom,
    deployment: Deployment,
    origin: String,
) -> Services {
    Arc::new(Application {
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
        account_checks: storage.account_checks,
        account_egress: storage.account_egress,
        account_batches: storage.account_batches,
        candidates: storage.candidates,
        catalog_admin: storage.catalog_admin,
        inference_access: storage.inference_access,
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
        management_reports: storage.management_reports,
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
        adjustments: storage.adjustments,
        orders: storage.orders,
        payments: storage.payments,
        refunds: storage.refunds,
        media_jobs: storage.media_jobs,
        image_stores: storage.image_stores,
        admission: storage.admission,
        leases: storage.leases,
        output_binding: storage.output_binding,
        settlement: storage.settlement,
        review: storage.review,
        recovery: storage.recovery,
        oauth: storage.oauth,
        mcp: storage.mcp,
        usage: storage.usage,
        provider_objects: storage.provider_objects,
        voices: storage.voices,
        #[cfg(feature = "fixtures")]
        hold_changes: storage.hold_changes,
        waiting: Arc::new(waiting),
        model_routes: routing::ModelRoutes::from(&deployment),
        deployment,
        origin,
        shutdown: CancellationToken::new(),
        rejections: Default::default(),
        tasks: TaskTracker::new(),
        inflating: tokio::sync::Semaphore::new(32),
        downloads: std::sync::Arc::new(tokio::sync::Semaphore::new(4)),
        login_budget: Arc::new(tokio::sync::Semaphore::new(4)),
        moderation: crate::moderation::queue(),
        lanes: Default::default(),
        admission_budget: Arc::new(tokio::sync::Semaphore::new(2048)),
    })
}

async fn maintenance(command: &str, args: Vec<String>) -> Result<(), &'static str> {
    let database = std::env::var("NEXTAPI_DATABASE").map_err(|_| "missing database")?;
    let PgStorage {
        telemetry,
        identity,
        account_reports,
        ..
    } = PgStorage::connect(&database)
        .await
        .map_err(|_| "database unavailable")?;
    if !matches!(identity.preflight().await, Ok(Installation::Ready)) {
        return Err("incompatible installation");
    }
    match (command, args.as_slice()) {
        ("profit-preview", [id]) => {
            let group = id
                .parse::<i64>()
                .ok()
                .and_then(|id| id.try_into().ok())
                .ok_or("invalid group")?;
            let report = account_reports
                .cost_report(group)
                .await
                .map_err(|_| "cost report unavailable")?;
            println!("{}", serde_json::Value::Array(report));
        }
        ("cleanup-ingress", [] | [_]) if args.first().is_none_or(|s| s == "--apply") => {
            let apply = !args.is_empty();
            let buckets = telemetry
                .expired_ingress(apply)
                .await
                .map_err(|_| "cleanup unavailable")?;
            println!("{}", serde_json::json!({"applied":apply,"buckets":buckets}));
        }
        _ => return Err("expected profit-preview GROUP or cleanup-ingress [--apply]"),
    }
    Ok(())
}
