mod common;
pub mod control;
pub mod dto;
pub mod federation;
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
    let inflating = api::http::boundary::InflationLimit(Arc::new(tokio::sync::Semaphore::new(32)));
    let boundary = api::http::boundary::Boundary {
        inflating: inflating.clone(),
        provider_policy: integrations.is_some(),
        protocol: integrations
            .as_ref()
            .and_then(|config| config.protocol.clone()),
        trusted_proxy: integrations
            .as_ref()
            .and_then(|config| config.trusted_proxy),
        origin: origin.clone(),
        shutdown: shutdown.clone(),
        throttle: Arc::new({
            let waiting = waiting.clone();
            move |ip, category, limit| {
                let waiting = waiting.clone();
                Box::pin(async move {
                    waiting
                        .throttle(ip, category, limit)
                        .await
                        .map_err(Into::into)
                })
            }
        }),
        reject_identity: Arc::new({
            let waiting = waiting.clone();
            move |ip| {
                let waiting = waiting.clone();
                Box::pin(async move { waiting.reject_identity(ip).await.map_err(Into::into) })
            }
        }),
    };
    let readiness = api::http::health::Readiness::new(shutdown.clone(), {
        let health = db.health();
        let waiting = waiting.clone();
        move || {
            let health = health.clone();
            let waiting = waiting.clone();
            async move { health.ping().await.is_ok() && waiting.ping().await.is_ok() }
        }
    });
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
        .merge(
            api::http::control::routes::Members {
                admin_users: post(control::members::create)
                    .with_state((db.member_admin(), login_budget.clone())),
                admin_users_batch: put(control::members::change).with_state(db.member_admin()),
                admin_users_id: delete(control::members::delete)
                    .with_state(db.member_admin())
                    .merge(patch(control::members::rename).with_state(db.member_admin())),
                admin_users_id_status: put(overview::set_status).with_state(db.member_admin()),
                admin_users_id_groups_group_rpm: put(overview::set_rpm)
                    .with_state(db.member_admin()),
                admin_users_id_permissions: axum::routing::put(identity::set_permissions)
                    .with_state(db.delegations()),
            }
            .bind(),
        )
        .merge(
            api::http::control::routes::Routing {
                admin_proxies: get(control::proxies::list)
                    .with_state((db.resource_inventory(), proxy_policy.clone()))
                    .merge(
                        put(control::proxies::save)
                            .with_state((db.proxies(), proxy_policy.clone())),
                    ),
                admin_proxies_id: delete(control::proxies::remove).with_state(db.proxies()),
                admin_accounts_id_clear_limit: post(control::proxies::clear)
                    .with_state(db.proxies()),
                admin_accounts_id_grok: get(inference::grok::policy)
                    .with_state(db.grok())
                    .merge(put(inference::grok::set_policy).with_state(db.grok())),
                admin_search_provider_group: get(inference::search::connector)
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
                admin_accounts_id_health: post(federation::checks::check)
                    .with_state(checks.clone()),
                admin_accounts_id_monitor: get(control::monitor::monitor).with_state((
                    db.account_reports(),
                    db.resource_inventory(),
                    proxy_policy.clone(),
                )),
                admin_accounts_id_models: put(control::monitor::sync).with_state(db.governance()),
                admin_accounts_policy: put(control::monitor::policy).with_state((
                    db.governance(),
                    db.resource_inventory(),
                    db.operation_results(),
                    proxy_policy.clone(),
                )),
                admin_groups_id_dispatch: get(control::dispatch::get)
                    .with_state(db.routing())
                    .merge(
                        put(control::dispatch::set)
                            .with_state((db.routing_admin(), model_routes.clone())),
                    ),
                admin_groups_id_factors: put(control::dispatch::factors).with_state(db.pricing()),
                admin_candidates_rebuild: post(control::dispatch::rebuild)
                    .with_state(db.dispatch()),
                admin_accounts_refresh: post(federation::checks::refresh_batch)
                    .with_state(checks.clone()),
                admin_accounts_id_refresh: post(federation::checks::refresh)
                    .with_state(checks.clone()),
                admin_accounts_id_authorization: get(federation::checks::status)
                    .with_state(db.account_reports())
                    .merge(put(federation::checks::bind_direct).with_state((
                        db.account_bindings(),
                        db.catalog(),
                        outbound.clone(),
                    )))
                    .merge(
                        delete(federation::checks::disconnect).with_state(db.account_bindings()),
                    ),
                admin_accounts_id_reset_credit: get(federation::resets::get)
                    .with_state(reset_offers.clone())
                    .merge(
                        post(federation::resets::redeem)
                            .with_state((reset_offers.clone(), db.operation_results())),
                    ),
                capabilities: get(catalog::capabilities)
                    .with_state((db.catalog(), model_routes.clone())),
                admin_groups: get(catalog::list_groups).with_state(db.catalog()).merge(
                    post(catalog::create_group).with_state((
                        db.catalog(),
                        db.catalog_admin(),
                        model_routes.clone(),
                    )),
                ),
                admin_accounts: get(catalog::list_accounts).with_state(db.catalog()).merge(
                    post(catalog::create_account).with_state((
                        db.catalog(),
                        db.catalog_admin(),
                        model_routes.clone(),
                    )),
                ),
                admin_accounts_id: get(catalog::get_account).with_state(db.catalog()).merge(
                    patch(catalog::update_account).with_state((
                        db.catalog(),
                        db.catalog_admin(),
                        waiting.clone(),
                    )),
                ),
                admin_accounts_batch_preview: post(catalog::preview_accounts)
                    .with_state(db.account_batches()),
                admin_accounts_batches: post(catalog::change_accounts)
                    .with_state((db.account_batches(), waiting.clone())),
            }
            .bind(),
        )
        .merge(
            api::http::control::routes::Operations {
                announcements: get(community::list).with_state(db.community()),
                announcements_id_read: put(community::read).with_state(db.community()),
                admin_announcements: get(community::published)
                    .with_state(db.community())
                    .merge(post(community::publish).with_state(db.announcements())),
                admin_announcements_id: put(community::edit)
                    .with_state(db.announcements())
                    .merge(delete(community::withdraw).with_state(db.announcements())),
                me_errors_id: get(control::signals::failure).with_state(db.user_signals()),
                admin_metrics: get(control::metrics::metrics)
                    .with_state((db.monitoring(), realtime_models.clone())),
                admin_metrics_live: get(control::metrics::live).with_state((
                    db.monitoring(),
                    realtime_models.clone(),
                    live_metrics.clone(),
                )),
                admin_error_visibility: put(control::metrics::visibility).with_state(db.metrics()),
                admin_system_events: get(control::metrics::events).with_state(db.monitoring()),
                me_errors: get(control::signals::failures).with_state(db.user_signals()),
                admin_mail_probe: post(control::templates::probe)
                    .with_state((integrations.clone(), waiting.clone())),
                public_integrations: get(federation::options::list)
                    .with_state((integrations.clone(), db.payments())),
                auth_callback_provider: get(federation::callback).with_state((
                    db.factors(),
                    issuer.clone(),
                    account_link.clone(),
                )),
                admin_audit: get(audit::list).with_state(db.audit()),
                admin_audit_retention: get(audit::policy)
                    .with_state(db.audit())
                    .merge(put(audit::update_policy).with_state(db.audit())),
                admin_audit_id: get(audit::get).with_state(db.audit()),
                admin_compliance: get(audit::compliance)
                    .with_state((integrations.clone(), db.audit()))
                    .merge(post(audit::confirm).with_state((integrations.clone(), db.audit()))),
                images: get(images::console::list)
                    .with_state(db.media_jobs())
                    .merge(
                        post(images::console::create)
                            .with_state((batch_submission.clone(), waiting.clone())),
                    ),
                images_grant_id: post(images::console::change).with_state(db.media_jobs()),
                images_grant_id_kind: get(images::console::download)
                    .with_state((downloads.clone(), db.media_jobs())),
                admin_image_stores: get(control::stores::stores)
                    .with_state(db.image_stores())
                    .merge(put(control::stores::set_store).with_state(db.media_jobs())),
                admin_image_stores_check: post(control::stores::test_store)
                    .with_state(db.media_jobs()),
                admin_templates_event_locale: get(control::templates::get)
                    .with_state((db.mail_templates(), origin.clone())),
                admin_templates: put(control::templates::save)
                    .with_state((db.mail_templates(), origin.clone())),
                admin_templates_preview: post(control::templates::preview)
                    .with_state(origin.clone()),
                admin_templates_event_locale_restore: post(control::templates::restore)
                    .with_state(db.mail_templates()),
                inbox: get(control::signals::inbox).with_state(db.user_signals()),
                availability: get(control::signals::availability).with_state(db.user_signals()),
                admin_traffic: get(control::signals::traffic).with_state(db.monitoring()),
                admin_alerts: get(control::signals::alerts)
                    .with_state(db.monitoring())
                    .merge(put(control::signals::set).with_state(db.signals())),
                admin_alerts_id: post(control::signals::acknowledge)
                    .with_state(db.signals())
                    .merge(delete(control::metrics::disable).with_state(db.metrics())),
                admin_routes_preview: post(pricing::preview_route).with_state((
                    db.catalog(),
                    db.tariffs(),
                    model_routes.clone(),
                )),
                admin_operations_archive: post(control::finance::archive).with_state(db.rebuild()),
                operations_id: get(control::get_operation).with_state(db.operation_results()),
                notices: get(control::finance::notices).with_state(db.user_signals()),
            }
            .bind(),
        )
        .merge(
            api::http::control::routes::Identity {
                admin_email_domains_domain: get(accounts::domain)
                    .with_state((integrations.clone(), db.promotions())),
                email_promotions_check: post(accounts::check_promotion)
                    .with_state((integrations.clone(), db.promotions())),
                me_authenticator: get(control::factors::status)
                    .with_state(db.factors())
                    .merge(
                        post(control::factors::configure)
                            .with_state((confirmation.clone(), verification.clone())),
                    ),
                me_email: post(accounts::bind).with_state((
                    confirmation.clone(),
                    verification.clone(),
                    outbox.clone(),
                    db.presence(),
                )),
                admin_users_id_identities: get(control::members::identities).with_state(db.oauth()),
                oauth_provider_start: post(federation::start).with_state((
                    db.catalog(),
                    db.identity(),
                    providers.clone(),
                )),
                oauth_provider_callback: get(federation::callback).with_state((
                    db.factors(),
                    issuer.clone(),
                    account_link.clone(),
                )),
                public_site: get(identity::public_site)
                    .with_state((db.control(), integrations.clone())),
                me: get(identity::current_user)
                    .merge(patch(accounts::update_profile).with_state(db.personal_profile())),
                me_password: post(accounts::change_password).with_state((
                    verification.clone(),
                    db.accounts(),
                    db.identity(),
                    login_budget.clone(),
                )),
                me_identities_provider: delete(accounts::unlink)
                    .with_state((verification.clone(), db.accounts())),
                email_invitations_check: post(accounts::check_invitation)
                    .with_state((db.community(), integrations.clone())),
                email_requests: post(accounts::request_email).with_state((
                    db.promotions(),
                    outbox.clone(),
                    db.community(),
                )),
                email_confirm: post(accounts::confirm_email).with_state((
                    integrations.clone(),
                    db.accounts(),
                    login_budget.clone(),
                )),
                sessions_verify: post(accounts::verify_session).with_state((
                    verification.clone(),
                    issuer.clone(),
                    db.accounts(),
                )),
                me_identities: get(federation::identities).with_state(providers.clone()),
                sessions: post(identity::create_session)
                    .with_state((
                        db.factors(),
                        outbox.clone(),
                        issuer.clone(),
                        login_budget.clone(),
                        waiting.clone(),
                    ))
                    .merge(delete(accounts::end_all).with_state(db.accounts())),
                sessions_refresh: post(identity::refresh_session).with_state(issuer.clone()),
                sessions_current: delete(identity::end_session)
                    .with_state((db.identity(), origin.clone())),
                keys: get(identity::list_keys)
                    .with_state(db.identity())
                    .merge(post(identity::create_key).with_state((db.identity(), db.routing()))),
                keys_id: get(identity::get_key)
                    .with_state(db.identity())
                    .merge(patch(identity::update_key).with_state(db.identity()))
                    .merge(delete(identity::revoke_key).with_state(db.identity())),
            }
            .bind(),
        )
        .merge(
            api::http::control::routes::Commerce {
                me_referrals: get(control::referrals::mine)
                    .with_state(db.affiliates())
                    .merge(post(control::referrals::transfer).with_state(db.payouts())),
                admin_affiliates: get(control::referrals::list)
                    .with_state(db.affiliates())
                    .merge(put(control::referrals::rules).with_state(db.affiliate_rules())),
                admin_affiliates_payout: post(control::referrals::payout).with_state(db.payouts()),
                admin_promotions: get(promotions::list)
                    .with_state(db.promotions())
                    .merge(post(promotions::create).with_state(db.promotions())),
                admin_promotions_id: get(promotions::get)
                    .with_state(db.promotions())
                    .merge(put(promotions::edit).with_state(db.promotions()))
                    .merge(delete(promotions::retire).with_state(db.promotions())),
                admin_promotions_id_uses: get(promotions::uses).with_state(db.promotions()),
                admin_vouchers: get(community::vouchers)
                    .with_state(db.community())
                    .merge(post(community::issue).with_state(db.voucher_admin())),
                me_redemptions: get(community::redemptions).with_state(db.community()),
                admin_vouchers_batch: put(community::batch).with_state(db.voucher_admin()),
                admin_vouchers_stats: get(community::stats).with_state(db.community()),
                admin_vouchers_export: get(community::export_vouchers).with_state(db.community()),
                admin_vouchers_id: delete(community::revoke).with_state(db.voucher_admin()),
                vouchers_redeem: post(community::redeem).with_state(db.redemptions()),
                admin_products: get(control::products::list)
                    .with_state((integrations.clone(), db.payments()))
                    .merge(
                        put(control::products::publish)
                            .with_state((integrations.clone(), db.payments())),
                    ),
                admin_orders: get(commerce::list_admin_orders).with_state(db.orders()),
                admin_orders_id_fulfill: post(commerce::retry_fulfillment).with_state(db.orders()),
                orders_id_refund_requests: post(commerce::request_refund).with_state(db.refunds()),
                admin_orders_id_refunds: get(commerce::pending_refunds).with_state(db.refunds()),
                admin_refunds: post(commerce::approve_refund).with_state(refund_driver.clone()),
                orders: post(commerce::create_order).with_state(checkout.clone()),
                orders_id_wechat: post(payment::wechat_start).with_state((
                    integrations.clone(),
                    db.orders(),
                    origin.clone(),
                    db.payments(),
                )),
                wechat_payment_callback: get(payment::wechat_callback).with_state((
                    integrations.clone(),
                    db.identity(),
                    db.orders(),
                    db.payments(),
                )),
                orders_id: get(commerce::get_order).with_state(checkout.clone()),
                orders_id_cancel: post(commerce::cancel_order).with_state(checkout.clone()),
                orders_id_confirm: post(commerce::confirm_order).with_state(checkout.clone()),
                admin_subscriptions: get(control::subscriptions::admin)
                    .with_state(db.entitlements())
                    .merge(
                        post(control::subscriptions::grant_subscription)
                            .with_state(db.subscriptions()),
                    ),
                subscriptions: get(control::subscriptions::list).with_state(db.entitlements()),
                admin_subscriptions_id: put(control::subscriptions::set)
                    .with_state(db.subscriptions()),
            }
            .bind(),
        )
        .merge(
            api::http::control::routes::Billing {
                admin_groups_id_tariff: get(control::tariffs::tariff)
                    .with_state(db.tariffs())
                    .merge(put(control::tariffs::change_tariff).with_state(db.pricing())),
                admin_accounts_id_limits: get(control::finance::account_limits)
                    .with_state(db.entitlements()),
                admin_limits: post(control::finance::create_limit).with_state(db.hard_limits()),
                admin_accounts_id_limits_limit_reset: post(control::finance::reset_account_limit)
                    .with_state(db.hard_limits()),
                admin_prices: post(pricing::create_price).with_state((
                    db.catalog(),
                    model_routes.clone(),
                    db.pricing(),
                )),
                admin_prices_preview: post(pricing::preview_price).with_state((
                    db.catalog(),
                    db.tariffs(),
                    model_routes.clone(),
                )),
                admin_wallets_id_rebuild: post(control::finance::rebuild).with_state(db.rebuild()),
                wallet: get(commerce::wallet).with_state(db.ledger()),
                usage: get(usage::list_usage).with_state(db.usage()),
                calls_id: get(usage::get_call).with_state(db.usage()),
                admin_reconciliation: get(control::finance::reconcile)
                    .with_state(db.reconciliation()),
                admin_reconciliation_windows: get(control::finance::windows)
                    .with_state(db.reconciliation()),
                admin_windows_id_rebuild: post(control::finance::rebuild_window)
                    .with_state(db.rebuild()),
                admin_adjustments: post(commerce::adjust_balance).with_state(db.adjustments()),
                admin_calls_id: get(usage::diagnose_call).with_state(db.usage()),
                admin_reviews: get(usage::list_reviews).with_state(db.usage()),
                admin_reviews_id_resolve: post(usage::resolve_review)
                    .with_state((db.review(), waiting.clone())),
            }
            .bind(),
        )
        .merge(api::http::control::overview::routes(db.overview()))
        .merge(control::publication::routes(
            integrations.clone(),
            db.members(),
            model_routes.clone(),
        ))
        .merge(control::governance::routes(
            db,
            proxy_policy.clone(),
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
        .merge(api::http::control::profiles::routes(db.profile_fields()))
        .merge(api::http::control::candidates::routes(db.candidates()))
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
        .merge(api::http::health::ingress_route(
            readiness.clone(),
            rejections.clone(),
        ))
        .merge(api::http::control::settings::routes(db.control()));
    #[cfg(feature = "fixtures")]
    let control = control.merge(api::http::fixtures::control_notice(
        post(commerce::simulate_notice).with_state((simulator.clone(), db.payments())),
    ));
    let control = control.merge(group_policy);
    let routes = Router::new()
        .merge(av::routes(
            db,
            invocation_access.clone(),
            media_stream.clone(),
            live_calls.clone(),
        ))
        .merge(
            api::http::media::Images {
                edit_image: post(images::api::edit)
                    .with_state((generation_request.clone(), inflating.clone()))
                    .layer(DefaultBodyLimit::max(8 * 1024 * 1024 + 16384)),
                generate_image: post(images::api::sync).with_state(generation_request.clone()),
                queue_image: post(images::api::create)
                    .with_state((invocation_access.clone(), batch_submission.clone())),
                image_batch: get(images::api::batch)
                    .with_state((invocation_access.clone(), db.media_jobs()))
                    .merge(
                        delete(images::api::batch)
                            .with_state((invocation_access.clone(), db.media_jobs())),
                    ),
                cancel_batch: post(images::api::batch)
                    .with_state((invocation_access.clone(), db.media_jobs())),
                batch_content: get(images::api::archive).with_state((
                    invocation_access.clone(),
                    downloads.clone(),
                    db.media_jobs(),
                )),
                image_task: get(images::api::task)
                    .with_state((invocation_access.clone(), db.media_jobs()))
                    .merge(
                        delete(images::api::task)
                            .with_state((invocation_access.clone(), db.media_jobs())),
                    ),
                cancel_task: post(images::api::task)
                    .with_state((invocation_access.clone(), db.media_jobs())),
                task_content: get(images::api::content).with_state((
                    invocation_access.clone(),
                    downloads.clone(),
                    db.media_jobs(),
                )),
            }
            .routes(),
        );
    #[cfg(feature = "fixtures")]
    let routes = routes.merge(api::http::fixtures::payment_notice(
        post(payment::receive).with_state((simulator, db.payments())),
    ));
    let inference_routes = api::http::inference::Endpoints {
        alpha_search: post(inference::search::alpha)
            .with_state((inference.clone(), invocation_access.clone())),
        compact: post(inference::history::compact)
            .with_state((inference.clone(), invocation_access.clone())),
        models: get(inference::models::list).with_state(discovery.clone()),
        model: get(inference::models::get).with_state(discovery.clone()),
        responses: post(inference::responses)
            .with_state((
                inference.clone(),
                media_stream.clone(),
                generation_request.clone(),
            ))
            .merge(get(inference::socket::responses).with_state(live_calls.clone())),
        search: post(inference::search::search)
            .with_state((inference.clone(), invocation_access.clone())),
        chat: post(inference::infer).with_state((inference.clone(), invocation_access.clone())),
        live: get(inference::socket::live).with_state(live_calls.clone()),
        response_tokens: post(inference::models::response_tokens)
            .with_state((inference.clone(), invocation_access.clone())),
        message_tokens: post(inference::models::count)
            .with_state((inference.clone(), invocation_access.clone())),
        messages: post(inference::messages)
            .with_state((inference.clone(), invocation_access.clone())),
        embeddings: post(inference::models::embed)
            .with_state((inference.clone(), invocation_access.clone())),
        generate: get(inference::models::get)
            .with_state(discovery.clone())
            .merge(
                post(inference::models::generate)
                    .with_state((inference.clone(), invocation_access.clone())),
            ),
        usage: get(inference::usage).with_state((db.usage(), waiting.clone())),
        system_one: post(inference::system_one)
            .with_state((inference.clone(), invocation_access.clone())),
        interactions: post(inference::objects::interact)
            .with_state((inference.clone(), invocation_access.clone())),
        caches: post(inference::objects::create)
            .with_state((inference.clone(), invocation_access.clone()))
            .merge(
                get(inference::objects::list)
                    .with_state((invocation_access.clone(), db.provider_objects())),
            ),
        cache: get(inference::objects::read)
            .with_state((inference.clone(), invocation_access.clone()))
            .merge(
                patch(inference::objects::update)
                    .with_state((inference.clone(), invocation_access.clone())),
            )
            .merge(
                delete(inference::objects::read)
                    .with_state((inference.clone(), invocation_access.clone())),
            ),
    }
    .routes();
    let routes = routes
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
        .merge(inference_routes)
        .merge(notices);
    api::http::router(routes, control, session, boundary, readiness, rejections)
}
