use api::http::assets;
mod boundary;
mod common;
pub mod control;
pub mod dto;
pub mod federation;
mod health;
pub(crate) use api::http::boundary::Rejections;
mod av;
mod images;
mod inference;
pub mod mcp;
pub(crate) mod payment;
use crate::{composition, moderation};
use axum::{
    Router,
    extract::DefaultBodyLimit,
    middleware,
    routing::{delete, get, patch, post},
};
use control::{accounts, audit, catalog, commerce, identity, pricing, usage};
use std::sync::Arc;
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use utoipa::{OpenApi, openapi};

pub fn contract() -> openapi::OpenApi {
    let meters = gateway::meter::CallOperation::NAMED
        .iter()
        .map(|&(name, operation)| {
            use gateway::meter::CallOperation::*;
            let meter = gateway::meter::spec(operation);
            // Preview-only operations have no publishable input profile.
            let transports = match operation {
                Transcribe => &["multipart"][..],
                AudioTurn => &["ws"][..],
                _ => &["json"][..],
            };
            (
                name,
                serde_json::json!({
                    "dimension": meter.name(),
                    "unit": meter.unit().as_str(),
                    "transports": transports,
                }),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    api::contract::complete(control::ControlApi::openapi(), meters)
}

pub(crate) struct Runtime {
    pub integrations: crate::integrations::Configured,
    pub checks: runtime::checks::Checks,
    pub refund_driver: runtime::refunds::Refunds,
    pub inference: crate::invoke::Driver,
    pub waiting: Arc<storage::RedisWaitRoom>,
    pub model_routes: crate::routing::ModelRoutes,
    pub origin: String,
    pub shutdown: CancellationToken,
    pub tasks: TaskTracker,
    pub rejections: Arc<Rejections>,
    pub downloads: composition::Downloads,
    pub moderation: composition::DetectorLimit,
    pub inspection: moderation::Inspection,
    pub detector_probe: moderation::DetectorProbe,
    pub admission_budget: composition::AdmissionBudget,
    #[cfg(feature = "fixtures")]
    pub simulator: Option<Arc<payments::simulated::Simulated>>,
}

pub(crate) fn routes(
    db: &storage::PgPools,
    runtime: Runtime,
    session: api::http::session::Session,
    group_policy: Router,
) -> Router {
    use axum::routing::put;
    use control::{community, overview, promotions};
    let Runtime {
        integrations,
        checks,
        refund_driver,
        inference,
        waiting,
        model_routes,
        origin,
        shutdown,
        tasks,
        rejections,
        downloads,
        moderation,
        inspection,
        detector_probe,
        admission_budget,
        #[cfg(feature = "fixtures")]
        simulator,
    } = runtime;
    let login_budget = composition::LoginBudget(Arc::new(tokio::sync::Semaphore::new(4)));
    let inflating = composition::InflationLimit(Arc::new(tokio::sync::Semaphore::new(32)));
    let boundary = boundary::Boundary {
        inflating: inflating.clone(),
        integrations: integrations.clone(),
        origin: origin.clone(),
        shutdown: shutdown.clone(),
        waiting: waiting.clone(),
    };
    let readiness = health::Readiness {
        health: db.health(),
        waiting: waiting.clone(),
        shutdown: shutdown.clone(),
    };
    let invocation_access = inference::InvocationAccess {
        admission: db.admission(),
        waiting: waiting.clone(),
    };
    let live_calls = inference::LiveCalls {
        engine: inference.clone(),
        gate: invocation_access.clone(),
        tasks: tasks.clone(),
        shutdown: shutdown.clone(),
    };
    let media_client = av::MediaClient {
        integrations: integrations.clone(),
        proxy_routes: db.proxy_routes(),
    };
    let media_launch = av::MediaLaunch {
        outbound: media_client.clone(),
        catalog: db.catalog(),
        admission_budget: admission_budget.clone(),
        media_jobs: db.media_jobs(),
        screening: inspection.clone(),
    };
    let media_stream = av::MediaStream {
        launch: media_launch.clone(),
        downloads: downloads.clone(),
    };
    let outbox = control::accounts::Outbox {
        accounts: db.accounts(),
        integrations: integrations.clone(),
        mail_templates: db.mail_templates(),
        origin: origin.clone(),
    };
    let checkout = control::commerce::Checkout {
        orders: db.orders(),
        payments: db.payments(),
        integrations: integrations.clone(),
    };
    let verification = control::factors::Verification {
        factors: db.factors(),
        integrations: integrations.clone(),
        waiting: waiting.clone(),
    };
    let confirmation = control::factors::Confirmation {
        identity: db.identity(),
        login_budget: login_budget.clone(),
        waiting: waiting.clone(),
    };
    let issuer = control::identity::Issuer {
        identity: db.identity(),
        members: db.members(),
        integrations: integrations.clone(),
        origin: origin.clone(),
    };
    let proxy_policy = control::proxies::ProxyPolicy {
        config: integrations.clone(),
        routes: db.proxy_routes(),
    };
    let outbound = federation::checks::Outbound {
        config: integrations.clone(),
        egress: db.account_egress(),
        routes: db.proxy_routes(),
    };
    let providers = federation::Providers {
        integrations: integrations.clone(),
        oauth: db.oauth(),
    };
    let account_link = federation::AccountLink {
        oauth: db.oauth(),
        account_bindings: db.account_bindings(),
        account_egress: db.account_egress(),
        proxy_routes: db.proxy_routes(),
    };
    let reset_offers = federation::resets::Offers {
        account_egress: db.account_egress(),
        integrations: integrations.clone(),
        proxy_routes: db.proxy_routes(),
        resets: db.resets(),
    };
    let batch_submission = images::BatchSubmission {
        catalog: db.catalog(),
        integrations: integrations.clone(),
        media_jobs: db.media_jobs(),
        screening: inspection.clone(),
    };
    let generation_request = images::api::GenerationRequest {
        batch: batch_submission.clone(),
        access: invocation_access.clone(),
        downloads: downloads.clone(),
        shutdown: shutdown.clone(),
    };
    let discovery = inference::models::Discovery {
        access: invocation_access.clone(),
        catalog: db.catalog(),
        model_routes: model_routes.clone(),
    };
    let realtime_models = control::metrics::RealtimeModels::new(&integrations);
    let live_metrics = control::metrics::LiveMetrics::new(
        &integrations,
        db.identity(),
        admission_budget.0.clone(),
        shutdown.clone(),
    );
    let notice_integrations = integrations.clone();
    let payment_store = db.payments();
    let notices = api::http::payment::notices(move |method, revision, notice| {
        let integrations = notice_integrations.clone();
        let store = payment_store.clone();
        async move {
            let rails =
                payment::rails(&integrations).ok_or(application::write::Failure::Missing)?;
            Ok(
                ::commerce::ConfirmPayment::notify(&store, rails, &method, revision, notice)
                    .await?,
            )
        }
    });
    let control = Router::new()
        .merge(control::governance::routes(
            db,
            proxy_policy.clone(),
            integrations.clone(),
            verification.clone(),
        ))
        .merge(control::passkeys::routes(
            db,
            origin.clone(),
            verification.clone(),
            issuer.clone(),
            integrations.clone(),
            waiting.clone(),
        ))
        .merge(control::notifications::routes(
            db,
            outbox.clone(),
            waiting.clone(),
            integrations.clone(),
        ))
        .merge(mcp::control(
            db,
            origin.clone(),
            confirmation.clone(),
            verification.clone(),
        ))
        .route(
            "/admin/groups/{id}/tariff",
            get(control::tariffs::tariff)
                .with_state(db.tariffs())
                .merge(put(control::tariffs::change_tariff).with_state(db.pricing())),
        )
        .route(
            "/me/referrals",
            get(control::referrals::mine)
                .with_state(db.affiliates())
                .merge(post(control::referrals::transfer).with_state(db.payouts())),
        )
        .route(
            "/admin/affiliates",
            get(control::referrals::list)
                .with_state(db.affiliates())
                .merge(put(control::referrals::rules).with_state(db.affiliate_rules())),
        )
        .route(
            "/admin/affiliates/payout",
            post(control::referrals::payout).with_state(db.payouts()),
        )
        .route(
            "/admin/profiles",
            get(control::profiles::profiles)
                .with_state(db.profile_fields())
                .merge(put(control::profiles::save_profiles).with_state(db.profile_fields())),
        )
        .route(
            "/admin/candidates",
            get(control::candidates::candidates).with_state(db.candidates()),
        )
        .merge(control::moderation::routes(
            db,
            integrations.clone(),
            moderation,
            detector_probe,
        ))
        .merge(control::operations::routes(
            db,
            integrations
                .as_ref()
                .is_some_and(|config| config.email.is_some()),
        ))
        .route(
            "/admin/promotions",
            get(promotions::list)
                .with_state(db.promotions())
                .merge(post(promotions::create).with_state(db.promotions())),
        )
        .route(
            "/admin/promotions/{id}",
            get(promotions::get)
                .with_state(db.promotions())
                .merge(put(promotions::edit).with_state(db.promotions()))
                .merge(delete(promotions::retire).with_state(db.promotions())),
        )
        .route(
            "/admin/promotions/{id}/uses",
            get(promotions::uses).with_state(db.promotions()),
        )
        .route(
            "/admin/email-domains/{domain}",
            get(accounts::domain).with_state((integrations.clone(), db.promotions())),
        )
        .route(
            "/email/promotions/check",
            post(accounts::check_promotion).with_state((integrations.clone(), db.promotions())),
        )
        .route(
            "/announcements",
            get(community::list).with_state(db.community()),
        )
        .route(
            "/announcements/{id}/read",
            put(community::read).with_state(db.community()),
        )
        .route(
            "/admin/announcements",
            get(community::published)
                .with_state(db.community())
                .merge(post(community::publish).with_state(db.announcements())),
        )
        .route(
            "/admin/announcements/{id}",
            put(community::edit)
                .with_state(db.announcements())
                .merge(delete(community::withdraw).with_state(db.announcements())),
        )
        .route(
            "/admin/vouchers",
            get(community::vouchers)
                .with_state(db.community())
                .merge(post(community::issue).with_state(db.voucher_admin())),
        )
        .route(
            "/me/redemptions",
            get(community::redemptions).with_state(db.community()),
        )
        .route(
            "/me/errors/{id}",
            get(control::signals::failure).with_state(db.user_signals()),
        )
        .route(
            "/admin/metrics",
            get(control::metrics::metrics).with_state((db.monitoring(), realtime_models.clone())),
        )
        .route(
            "/admin/metrics/live",
            get(control::metrics::live).with_state((
                db.monitoring(),
                realtime_models.clone(),
                live_metrics.clone(),
            )),
        )
        .route(
            "/admin/error-visibility",
            put(control::metrics::visibility).with_state(db.metrics()),
        )
        .route(
            "/me/authenticator",
            get(control::factors::status)
                .with_state(db.factors())
                .merge(
                    post(control::factors::configure)
                        .with_state((confirmation.clone(), verification.clone())),
                ),
        )
        .route(
            "/me/email",
            post(accounts::bind).with_state((
                confirmation.clone(),
                verification.clone(),
                outbox.clone(),
                db.presence(),
            )),
        )
        .route(
            "/admin/system-events",
            get(control::metrics::events).with_state(db.monitoring()),
        )
        .route(
            "/me/errors",
            get(control::signals::failures).with_state(db.user_signals()),
        )
        .route(
            "/admin/vouchers/batch",
            put(community::batch).with_state(db.voucher_admin()),
        )
        .route(
            "/admin/vouchers/stats",
            get(community::stats).with_state(db.community()),
        )
        .route(
            "/admin/vouchers/export",
            get(community::export_vouchers).with_state(db.community()),
        )
        .route(
            "/admin/vouchers/{id}",
            delete(community::revoke).with_state(db.voucher_admin()),
        )
        .route(
            "/vouchers/redeem",
            post(community::redeem).with_state(db.redemptions()),
        )
        .route(
            "/me/overview",
            get(overview::workspace).with_state(db.overview()),
        )
        .route(
            "/admin/products",
            get(control::products::list)
                .with_state((integrations.clone(), db.payments()))
                .merge(
                    put(control::products::publish)
                        .with_state((integrations.clone(), db.payments())),
                ),
        )
        .route(
            "/admin/mail/probe",
            post(control::templates::probe).with_state((integrations.clone(), waiting.clone())),
        )
        .route(
            "/admin/proxies",
            get(control::proxies::list)
                .with_state((db.resource_inventory(), proxy_policy.clone()))
                .merge(
                    put(control::proxies::save).with_state((db.proxies(), proxy_policy.clone())),
                ),
        )
        .route(
            "/admin/proxies/{id}",
            delete(control::proxies::remove).with_state(db.proxies()),
        )
        .route(
            "/admin/accounts/{id}/clear-limit",
            post(control::proxies::clear).with_state(db.proxies()),
        )
        .route(
            "/admin/overview",
            get(overview::operations).with_state(db.overview()),
        )
        .route(
            "/admin/accounts/activity",
            get(overview::activity).with_state(db.overview()),
        )
        .route(
            "/admin/users",
            get(overview::users).with_state(db.overview()).merge(
                post(control::members::create)
                    .with_state((db.member_admin(), login_budget.clone())),
            ),
        )
        .route(
            "/admin/users/batch",
            put(control::members::change).with_state(db.member_admin()),
        )
        .route(
            "/admin/users/{id}",
            delete(control::members::delete)
                .with_state(db.member_admin())
                .merge(patch(control::members::rename).with_state(db.member_admin())),
        )
        .route(
            "/admin/users/{id}/identities",
            get(control::members::identities).with_state(db.oauth()),
        )
        .route(
            "/admin/users/{id}/status",
            put(overview::set_status).with_state(db.member_admin()),
        )
        .route(
            "/admin/users/{id}/groups/{group}/rpm",
            put(overview::set_rpm).with_state(db.member_admin()),
        )
        .route(
            "/admin/accounts/{id}/grok",
            get(inference::grok::policy)
                .with_state(db.grok())
                .merge(put(inference::grok::set_policy).with_state(db.grok())),
        )
        .route(
            "/admin/search/{provider}/{group}",
            get(inference::search::connector)
                .with_state((integrations.clone(), db.search(), waiting.clone()))
                .merge(post(inference::search::connector).with_state((
                    integrations.clone(),
                    db.search(),
                    waiting.clone(),
                )))
                .merge(delete(inference::search::connector).with_state((
                    integrations.clone(),
                    db.search(),
                    waiting.clone(),
                ))),
        )
        .route(
            "/public/integrations",
            get(federation::options::list).with_state((integrations.clone(), db.payments())),
        )
        .route(
            "/oauth/{provider}/start",
            post(federation::start).with_state((db.catalog(), db.identity(), providers.clone())),
        )
        .route(
            "/oauth/{provider}/callback",
            get(federation::callback).with_state((
                db.factors(),
                issuer.clone(),
                account_link.clone(),
            )),
        )
        .route(
            "/auth/callback/{provider}",
            get(federation::callback).with_state((
                db.factors(),
                issuer.clone(),
                account_link.clone(),
            )),
        )
        .route(
            "/admin/ingress",
            get(health::ingress).with_state((readiness.clone(), rejections.clone())),
        )
        .route("/admin/audit", get(audit::list).with_state(db.audit()))
        .route(
            "/admin/audit/retention",
            get(audit::policy)
                .with_state(db.audit())
                .merge(put(audit::update_policy).with_state(db.audit())),
        )
        .route("/admin/audit/{id}", get(audit::get).with_state(db.audit()))
        .route(
            "/admin/compliance",
            get(audit::compliance)
                .with_state((integrations.clone(), db.audit()))
                .merge(post(audit::confirm).with_state((integrations.clone(), db.audit()))),
        )
        .route(
            "/admin/accounts/{id}/health",
            post(federation::checks::check).with_state(checks.clone()),
        )
        .route(
            "/admin/accounts/{id}/monitor",
            get(control::monitor::monitor).with_state((
                db.account_reports(),
                db.resource_inventory(),
                proxy_policy.clone(),
            )),
        )
        .route(
            "/admin/accounts/{id}/models",
            put(control::monitor::sync).with_state(db.governance()),
        )
        .route(
            "/admin/accounts/policy",
            put(control::monitor::policy).with_state((
                db.governance(),
                db.resource_inventory(),
                db.operation_results(),
                proxy_policy.clone(),
            )),
        )
        .route(
            "/admin/groups/{id}/dispatch",
            get(control::dispatch::get).with_state(db.routing()).merge(
                put(control::dispatch::set).with_state((db.routing_admin(), model_routes.clone())),
            ),
        )
        .route(
            "/admin/groups/{id}/factors",
            put(control::dispatch::factors).with_state(db.pricing()),
        )
        .route(
            "/admin/candidates/rebuild",
            post(control::dispatch::rebuild).with_state(db.dispatch()),
        )
        .route(
            "/images",
            get(images::console::list)
                .with_state(db.media_jobs())
                .merge(
                    post(images::console::create)
                        .with_state((batch_submission.clone(), waiting.clone())),
                ),
        )
        .route(
            "/images/{grant}/{id}",
            post(images::console::change).with_state(db.media_jobs()),
        )
        .route(
            "/images/{grant}/{id}/{kind}",
            get(images::console::download).with_state((downloads.clone(), db.media_jobs())),
        )
        .route(
            "/admin/image-stores",
            get(control::stores::stores)
                .with_state(db.image_stores())
                .merge(put(control::stores::set_store).with_state(db.media_jobs())),
        )
        .route(
            "/admin/image-stores/check",
            post(control::stores::test_store).with_state(db.media_jobs()),
        )
        .route(
            "/admin/templates/{event}/{locale}",
            get(control::templates::get).with_state((db.mail_templates(), origin.clone())),
        )
        .route(
            "/admin/templates",
            put(control::templates::save).with_state((db.mail_templates(), origin.clone())),
        )
        .route(
            "/admin/templates/preview",
            post(control::templates::preview).with_state(origin.clone()),
        )
        .route(
            "/admin/templates/{event}/{locale}/restore",
            post(control::templates::restore).with_state(db.mail_templates()),
        )
        .route(
            "/inbox",
            get(control::signals::inbox).with_state(db.user_signals()),
        )
        .route(
            "/availability",
            get(control::signals::availability).with_state(db.user_signals()),
        )
        .route(
            "/admin/traffic",
            get(control::signals::traffic).with_state(db.monitoring()),
        )
        .route(
            "/admin/alerts",
            get(control::signals::alerts)
                .with_state(db.monitoring())
                .merge(put(control::signals::set).with_state(db.signals())),
        )
        .route(
            "/admin/alerts/{id}",
            post(control::signals::acknowledge)
                .with_state(db.signals())
                .merge(delete(control::metrics::disable).with_state(db.metrics())),
        )
        .route(
            "/admin/accounts/refresh",
            post(federation::checks::refresh_batch).with_state(checks.clone()),
        )
        .route(
            "/admin/accounts/{id}/refresh",
            post(federation::checks::refresh).with_state(checks.clone()),
        )
        .route(
            "/admin/accounts/{id}/authorization",
            get(federation::checks::status)
                .with_state(db.account_reports())
                .merge(put(federation::checks::bind_direct).with_state((
                    db.account_bindings(),
                    db.catalog(),
                    outbound.clone(),
                )))
                .merge(delete(federation::checks::disconnect).with_state(db.account_bindings())),
        )
        .route(
            "/public/documents/{id}/image",
            get(control::publication::document_image).with_state(integrations.clone()),
        )
        .route(
            "/admin/accounts/{id}/reset-credit",
            get(federation::resets::get)
                .with_state(reset_offers.clone())
                .merge(
                    post(federation::resets::redeem)
                        .with_state((reset_offers.clone(), db.operation_results())),
                ),
        )
        .route(
            "/public/content",
            get(control::publication::content).with_state((
                integrations.clone(),
                db.members(),
                model_routes.clone(),
            )),
        )
        .route(
            "/public/site",
            get(identity::public_site).with_state((db.control(), integrations.clone())),
        )
        .route(
            "/me",
            get(identity::current_user)
                .merge(patch(accounts::update_profile).with_state(db.personal_profile())),
        )
        .route(
            "/me/password",
            post(accounts::change_password).with_state((
                verification.clone(),
                db.accounts(),
                db.identity(),
                login_budget.clone(),
            )),
        )
        .route(
            "/me/identities/{provider}",
            delete(accounts::unlink).with_state((verification.clone(), db.accounts())),
        )
        .route(
            "/email/invitations/check",
            post(accounts::check_invitation).with_state((db.community(), integrations.clone())),
        )
        .route(
            "/email/requests",
            post(accounts::request_email).with_state((
                db.promotions(),
                outbox.clone(),
                db.community(),
            )),
        )
        .route(
            "/email/confirm",
            post(accounts::confirm_email).with_state((
                integrations.clone(),
                db.accounts(),
                login_budget.clone(),
            )),
        )
        .route(
            "/sessions/verify",
            post(accounts::verify_session).with_state((
                verification.clone(),
                issuer.clone(),
                db.accounts(),
            )),
        )
        .route(
            "/me/identities",
            get(federation::identities).with_state(providers.clone()),
        )
        .route(
            "/sessions",
            post(identity::create_session)
                .with_state((
                    db.factors(),
                    outbox.clone(),
                    issuer.clone(),
                    login_budget.clone(),
                    waiting.clone(),
                ))
                .merge(delete(accounts::end_all).with_state(db.accounts())),
        )
        .route(
            "/sessions/refresh",
            post(identity::refresh_session).with_state(issuer.clone()),
        )
        .route(
            "/sessions/current",
            delete(identity::end_session).with_state((db.identity(), origin.clone())),
        )
        .route(
            "/keys",
            get(identity::list_keys)
                .with_state(db.identity())
                .merge(post(identity::create_key).with_state((db.identity(), db.routing()))),
        )
        .route(
            "/keys/{id}",
            get(identity::get_key)
                .with_state(db.identity())
                .merge(patch(identity::update_key).with_state(db.identity()))
                .merge(delete(identity::revoke_key).with_state(db.identity())),
        )
        .route(
            "/capabilities",
            get(catalog::capabilities).with_state((db.catalog(), model_routes.clone())),
        )
        .route(
            "/admin/groups",
            get(catalog::list_groups).with_state(db.catalog()).merge(
                post(catalog::create_group).with_state((
                    db.catalog(),
                    db.catalog_admin(),
                    model_routes.clone(),
                )),
            ),
        )
        .route(
            "/admin/accounts",
            get(catalog::list_accounts).with_state(db.catalog()).merge(
                post(catalog::create_account).with_state((
                    db.catalog(),
                    db.catalog_admin(),
                    model_routes.clone(),
                )),
            ),
        )
        .route(
            "/admin/accounts/{id}",
            get(catalog::get_account).with_state(db.catalog()).merge(
                patch(catalog::update_account).with_state((
                    db.catalog(),
                    db.catalog_admin(),
                    waiting.clone(),
                )),
            ),
        )
        .route(
            "/admin/settings/{section}",
            get(control::settings::get_settings)
                .with_state(db.control())
                .merge(patch(control::settings::update_settings).with_state(db.control())),
        )
        .route(
            "/admin/accounts/batch-preview",
            post(catalog::preview_accounts).with_state(db.account_batches()),
        )
        .route(
            "/admin/accounts/batches",
            post(catalog::change_accounts).with_state((db.account_batches(), waiting.clone())),
        )
        .route(
            "/admin/orders",
            get(commerce::list_admin_orders).with_state(db.orders()),
        )
        .route(
            "/admin/orders/{id}/fulfill",
            post(commerce::retry_fulfillment).with_state(db.orders()),
        )
        .route(
            "/admin/accounts/{id}/limits",
            get(control::finance::account_limits).with_state(db.entitlements()),
        )
        .route(
            "/admin/limits",
            post(control::finance::create_limit).with_state(db.hard_limits()),
        )
        .route(
            "/admin/accounts/{id}/limits/{limit}/reset",
            post(control::finance::reset_account_limit).with_state(db.hard_limits()),
        )
        .route(
            "/admin/users/{id}/permissions",
            axum::routing::put(identity::set_permissions).with_state(db.delegations()),
        )
        .route(
            "/admin/prices",
            post(pricing::create_price).with_state((
                db.catalog(),
                model_routes.clone(),
                db.pricing(),
            )),
        )
        .route(
            "/admin/routes/preview",
            post(pricing::preview_route).with_state((
                db.catalog(),
                db.tariffs(),
                model_routes.clone(),
            )),
        )
        .route(
            "/admin/prices/preview",
            post(pricing::preview_price).with_state((
                db.catalog(),
                db.tariffs(),
                model_routes.clone(),
            )),
        )
        .route(
            "/admin/wallets/{id}/rebuild",
            post(control::finance::rebuild).with_state(db.rebuild()),
        )
        .route(
            "/admin/operations/archive",
            post(control::finance::archive).with_state(db.rebuild()),
        )
        .route(
            "/operations/{id}",
            get(control::get_operation).with_state(db.operation_results()),
        )
        .route(
            "/orders/{id}/refund-requests",
            post(commerce::request_refund).with_state(db.refunds()),
        )
        .route(
            "/admin/orders/{id}/refunds",
            get(commerce::pending_refunds).with_state(db.refunds()),
        )
        .route(
            "/admin/refunds",
            post(commerce::approve_refund).with_state(refund_driver.clone()),
        )
        .route(
            "/orders",
            post(commerce::create_order).with_state(checkout.clone()),
        )
        .route(
            "/orders/{id}/wechat",
            post(payment::wechat_start).with_state((
                integrations.clone(),
                db.orders(),
                origin.clone(),
                db.payments(),
            )),
        )
        .route(
            "/wechat/payment/callback",
            get(payment::wechat_callback).with_state((
                integrations.clone(),
                db.identity(),
                db.orders(),
                db.payments(),
            )),
        )
        .route(
            "/orders/{id}",
            get(commerce::get_order).with_state(checkout.clone()),
        )
        .route(
            "/orders/{id}/cancel",
            post(commerce::cancel_order).with_state(checkout.clone()),
        )
        .route(
            "/orders/{id}/confirm",
            post(commerce::confirm_order).with_state(checkout.clone()),
        )
        .route("/wallet", get(commerce::wallet).with_state(db.ledger()))
        .route("/usage", get(usage::list_usage).with_state(db.usage()))
        .route("/calls/{id}", get(usage::get_call).with_state(db.usage()))
        .route(
            "/admin/subscriptions",
            get(control::subscriptions::admin)
                .with_state(db.entitlements())
                .merge(
                    post(control::subscriptions::grant_subscription).with_state(db.subscriptions()),
                ),
        )
        .route(
            "/admin/reconciliation",
            get(control::finance::reconcile).with_state(db.reconciliation()),
        )
        .route(
            "/notices",
            get(control::finance::notices).with_state(db.user_signals()),
        )
        .route(
            "/admin/reconciliation/windows",
            get(control::finance::windows).with_state(db.reconciliation()),
        )
        .route(
            "/admin/windows/{id}/rebuild",
            post(control::finance::rebuild_window).with_state(db.rebuild()),
        )
        .route(
            "/admin/adjustments",
            post(commerce::adjust_balance).with_state(db.adjustments()),
        )
        .route(
            "/subscriptions",
            get(control::subscriptions::list).with_state(db.entitlements()),
        )
        .route(
            "/admin/subscriptions/{id}",
            put(control::subscriptions::set).with_state(db.subscriptions()),
        )
        .route(
            "/admin/calls/{id}",
            get(usage::diagnose_call).with_state(db.usage()),
        )
        .route(
            "/admin/reviews",
            get(usage::list_reviews).with_state(db.usage()),
        )
        .route(
            "/admin/reviews/{id}/resolve",
            post(usage::resolve_review).with_state((db.review(), waiting.clone())),
        );
    #[cfg(feature = "fixtures")]
    let control = control.route(
        "/orders/{id}/notice",
        post(commerce::simulate_notice).with_state((simulator.clone(), db.payments())),
    );
    let control = control
        .merge(group_policy)
        .route_layer(axum::Extension(session))
        .route_layer(middleware::from_fn_with_state(
            origin.clone(),
            api::http::boundary::origin,
        ));
    let routes = Router::new()
        .merge(av::routes(
            db,
            invocation_access.clone(),
            media_stream.clone(),
            live_calls.clone(),
        ))
        .route(
            "/v1/images/edits",
            post(images::api::edit)
                .with_state((generation_request.clone(), inflating.clone()))
                .layer(DefaultBodyLimit::max(8 * 1024 * 1024 + 16384)),
        )
        .route(
            "/v1/images/generations",
            post(images::api::sync).with_state(generation_request.clone()),
        )
        .route(
            "/v1/images/generations/async",
            post(images::api::create)
                .with_state((invocation_access.clone(), batch_submission.clone())),
        )
        .route(
            "/v1/images/batches/{id}",
            get(images::api::batch)
                .with_state((invocation_access.clone(), db.media_jobs()))
                .merge(
                    delete(images::api::batch)
                        .with_state((invocation_access.clone(), db.media_jobs())),
                ),
        )
        .route(
            "/v1/images/batches/{id}/cancel",
            post(images::api::batch).with_state((invocation_access.clone(), db.media_jobs())),
        )
        .route(
            "/v1/images/batches/{id}/content",
            get(images::api::archive).with_state((
                invocation_access.clone(),
                downloads.clone(),
                db.media_jobs(),
            )),
        )
        .route(
            "/v1/images/tasks/{id}",
            get(images::api::task)
                .with_state((invocation_access.clone(), db.media_jobs()))
                .merge(
                    delete(images::api::task)
                        .with_state((invocation_access.clone(), db.media_jobs())),
                ),
        )
        .route(
            "/v1/images/tasks/{id}/cancel",
            post(images::api::task).with_state((invocation_access.clone(), db.media_jobs())),
        )
        .route(
            "/v1/images/tasks/{id}/content",
            get(images::api::content).with_state((
                invocation_access.clone(),
                downloads.clone(),
                db.media_jobs(),
            )),
        );
    #[cfg(feature = "fixtures")]
    let routes = routes.route(
        "/payments/simulated/notify",
        post(payment::receive)
            .with_state((simulator.clone(), db.payments()))
            .layer(DefaultBodyLimit::max(2048)),
    );
    let responses = Router::new()
        .route(
            "/alpha/search",
            post(inference::search::alpha)
                .with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/responses/compact",
            post(inference::history::compact)
                .with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/models",
            get(inference::models::list).with_state(discovery.clone()),
        )
        .route(
            "/models/{model}",
            get(inference::models::get).with_state(discovery.clone()),
        )
        .route(
            "/responses",
            post(inference::responses)
                .with_state((
                    inference.clone(),
                    media_stream.clone(),
                    generation_request.clone(),
                ))
                .merge(get(inference::socket::responses).with_state(live_calls.clone())),
        );
    let openai = responses
        .clone()
        .route(
            "/web_search",
            post(inference::search::search)
                .with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/x_search",
            post(inference::search::search)
                .with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/chat/completions",
            post(inference::infer).with_state((inference.clone(), invocation_access.clone())),
        );
    routes
        .merge(mcp::routes(
            db,
            origin.clone(),
            integrations
                .as_ref()
                .is_some_and(|config| config.publication.admin_only),
            shutdown.clone(),
            model_routes,
            waiting.clone(),
        ))
        .nest("/api/v2", control)
        .nest("/backend-api/codex", responses)
        .nest("/v1", openai.clone())
        .merge(openai)
        .route(
            "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent",
            get(inference::socket::live).with_state(live_calls.clone()),
        )
        .route(
            "/v1/responses/input_tokens",
            post(inference::models::response_tokens)
                .with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/v1/messages/count_tokens",
            post(inference::models::count)
                .with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/v1/messages",
            post(inference::messages).with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/v1/embeddings",
            post(inference::models::embed)
                .with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/v1beta/models",
            get(inference::models::list).with_state(discovery.clone()),
        )
        .route(
            "/v1beta/models/{model}",
            get(inference::models::get)
                .with_state(discovery.clone())
                .merge(
                    post(inference::models::generate)
                        .with_state((inference.clone(), invocation_access.clone())),
                ),
        )
        .route(
            "/v1/usage",
            get(inference::usage).with_state((db.usage(), waiting.clone())),
        )
        .route(
            "/antigravity/models",
            get(inference::models::list).with_state(discovery.clone()),
        )
        .route(
            "/antigravity/v1/models",
            get(inference::models::list).with_state(discovery.clone()),
        )
        .route(
            "/antigravity/v1/usage",
            get(inference::usage).with_state((db.usage(), waiting.clone())),
        )
        .route(
            "/antigravity/v1/messages",
            post(inference::messages).with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/antigravity/v1/messages/count_tokens",
            post(inference::models::count)
                .with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/antigravity/v1beta/models",
            get(inference::models::list).with_state(discovery.clone()),
        )
        .route(
            "/antigravity/v1beta/models/{model}",
            get(inference::models::get)
                .with_state(discovery.clone())
                .merge(
                    post(inference::models::generate)
                        .with_state((inference.clone(), invocation_access.clone())),
                ),
        )
        .route(
            "/v1/systemone",
            post(inference::system_one).with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/v1beta/interactions",
            post(inference::objects::interact)
                .with_state((inference.clone(), invocation_access.clone())),
        )
        .route(
            "/v1beta/cachedContents",
            post(inference::objects::create)
                .with_state((inference.clone(), invocation_access.clone()))
                .merge(
                    get(inference::objects::list)
                        .with_state((invocation_access.clone(), db.provider_objects())),
                ),
        )
        .route(
            "/v1beta/cachedContents/{id}",
            get(inference::objects::read)
                .with_state((inference.clone(), invocation_access.clone()))
                .merge(
                    patch(inference::objects::update)
                        .with_state((inference.clone(), invocation_access.clone())),
                )
                .merge(
                    delete(inference::objects::read)
                        .with_state((inference.clone(), invocation_access.clone())),
                ),
        )
        .merge(notices)
        .route(
            "/health/ready",
            get(health::ready).with_state(readiness.clone()),
        )
        .route("/health/live", get(|| async { "ok" }))
        .fallback(assets::serve)
        .layer(DefaultBodyLimit::max(boundary::BODY_LIMIT))
        .layer(middleware::from_fn_with_state(boundary, boundary::enforce))
        .layer(middleware::from_fn_with_state(
            api::http::boundary::Context {
                rejections,
                record: api::http::request_log::record,
            },
            api::http::boundary::context,
        ))
}
