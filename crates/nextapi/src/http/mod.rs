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
use crate::{Services, moderation};
use axum::{
    Router,
    extract::{DefaultBodyLimit, FromRef},
    middleware,
    routing::{delete, get, post},
};
use control::{accounts, audit, catalog, commerce, identity, pricing, usage};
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

pub fn routes(app: Services, group_policy: Router<Services>) -> Router {
    use axum::routing::put;
    use control::{community, overview, promotions};
    let integrations = crate::integrations::Configured::from_ref(&app);
    let payment_store = storage::PgPayments::from_ref(&app);
    let notices = api::http::payment::notices(move |method, revision, notice| {
        let integrations = integrations.clone();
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
        .merge(control::governance::routes())
        .merge(control::passkeys::routes())
        .merge(control::notifications::routes())
        .merge(mcp::control())
        .route(
            "/admin/groups/{id}/tariff",
            get(control::tariffs::tariff).put(control::tariffs::change_tariff),
        )
        .route(
            "/me/referrals",
            get(control::referrals::mine).post(control::referrals::transfer),
        )
        .route(
            "/admin/affiliates",
            get(control::referrals::list).put(control::referrals::rules),
        )
        .route("/admin/affiliates/payout", post(control::referrals::payout))
        .route(
            "/admin/profiles",
            get(control::profiles::profiles).put(control::profiles::save_profiles),
        )
        .route("/admin/candidates", get(control::candidates::candidates))
        .merge(control::moderation::routes())
        .merge(control::operations::routes())
        .route(
            "/admin/promotions",
            get(promotions::list).post(promotions::create),
        )
        .route(
            "/admin/promotions/{id}",
            get(promotions::get)
                .put(promotions::edit)
                .delete(promotions::retire),
        )
        .route("/admin/promotions/{id}/uses", get(promotions::uses))
        .route("/admin/email-domains/{domain}", get(accounts::domain))
        .route("/email/promotions/check", post(accounts::check_promotion))
        .route("/announcements", get(community::list))
        .route("/announcements/{id}/read", put(community::read))
        .route(
            "/admin/announcements",
            get(community::published).post(community::publish),
        )
        .route(
            "/admin/announcements/{id}",
            put(community::edit).delete(community::withdraw),
        )
        .route(
            "/admin/vouchers",
            get(community::vouchers).post(community::issue),
        )
        .route("/me/redemptions", get(community::redemptions))
        .route("/me/errors/{id}", get(control::signals::failure))
        .route("/admin/metrics", get(control::metrics::metrics))
        .route("/admin/metrics/live", get(control::metrics::live))
        .route("/admin/error-visibility", put(control::metrics::visibility))
        .route(
            "/me/authenticator",
            get(control::factors::status).post(control::factors::configure),
        )
        .route("/me/email", post(accounts::bind))
        .route("/admin/system-events", get(control::metrics::events))
        .route("/me/errors", get(control::signals::failures))
        .route("/admin/vouchers/batch", put(community::batch))
        .route("/admin/vouchers/stats", get(community::stats))
        .route("/admin/vouchers/export", get(community::export_vouchers))
        .route("/admin/vouchers/{id}", delete(community::revoke))
        .route("/vouchers/redeem", post(community::redeem))
        .route("/me/overview", get(overview::workspace))
        .route(
            "/admin/products",
            get(control::products::list).put(control::products::publish),
        )
        .route("/admin/mail/probe", post(control::templates::probe))
        .route(
            "/admin/proxies",
            get(control::proxies::list).put(control::proxies::save),
        )
        .route("/admin/proxies/{id}", delete(control::proxies::remove))
        .route(
            "/admin/accounts/{id}/clear-limit",
            post(control::proxies::clear),
        )
        .route("/admin/overview", get(overview::operations))
        .route("/admin/accounts/activity", get(overview::activity))
        .route(
            "/admin/users",
            get(overview::users).post(control::members::create),
        )
        .route("/admin/users/batch", put(control::members::change))
        .route(
            "/admin/users/{id}",
            delete(control::members::delete).patch(control::members::rename),
        )
        .route(
            "/admin/users/{id}/identities",
            get(control::members::identities),
        )
        .route("/admin/users/{id}/status", put(overview::set_status))
        .route(
            "/admin/users/{id}/groups/{group}/rpm",
            put(overview::set_rpm),
        )
        .route(
            "/admin/accounts/{id}/grok",
            get(inference::grok::policy).put(inference::grok::set_policy),
        )
        .route(
            "/admin/search/{provider}/{group}",
            get(inference::search::connector)
                .post(inference::search::connector)
                .delete(inference::search::connector),
        )
        .route("/public/integrations", get(federation::options::list))
        .route("/oauth/{provider}/start", post(federation::start))
        .route("/oauth/{provider}/callback", get(federation::callback))
        .route("/auth/callback/{provider}", get(federation::callback))
        .route("/admin/ingress", get(health::ingress))
        .route("/admin/audit", get(audit::list))
        .route(
            "/admin/audit/retention",
            get(audit::policy).put(audit::update_policy),
        )
        .route("/admin/audit/{id}", get(audit::get))
        .route(
            "/admin/compliance",
            get(audit::compliance).post(audit::confirm),
        )
        .route(
            "/admin/accounts/{id}/health",
            post(federation::checks::check),
        )
        .route(
            "/admin/accounts/{id}/monitor",
            get(control::monitor::monitor),
        )
        .route("/admin/accounts/{id}/models", put(control::monitor::sync))
        .route("/admin/accounts/policy", put(control::monitor::policy))
        .route(
            "/admin/groups/{id}/dispatch",
            get(control::dispatch::get).put(control::dispatch::set),
        )
        .route(
            "/admin/groups/{id}/factors",
            put(control::dispatch::factors),
        )
        .route(
            "/admin/candidates/rebuild",
            post(control::dispatch::rebuild),
        )
        .route(
            "/images",
            get(images::console::list).post(images::console::create),
        )
        .route("/images/{grant}/{id}", post(images::console::change))
        .route(
            "/images/{grant}/{id}/{kind}",
            get(images::console::download),
        )
        .route(
            "/admin/image-stores",
            get(control::stores::stores).put(control::stores::set_store),
        )
        .route(
            "/admin/image-stores/check",
            post(control::stores::test_store),
        )
        .route(
            "/admin/templates/{event}/{locale}",
            get(control::templates::get),
        )
        .route("/admin/templates", put(control::templates::save))
        .route(
            "/admin/templates/preview",
            post(control::templates::preview),
        )
        .route(
            "/admin/templates/{event}/{locale}/restore",
            post(control::templates::restore),
        )
        .route("/inbox", get(control::signals::inbox))
        .route("/availability", get(control::signals::availability))
        .route("/admin/traffic", get(control::signals::traffic))
        .route(
            "/admin/alerts",
            get(control::signals::alerts).put(control::signals::set),
        )
        .route(
            "/admin/alerts/{id}",
            post(control::signals::acknowledge).delete(control::metrics::disable),
        )
        .route(
            "/admin/accounts/refresh",
            post(federation::checks::refresh_batch),
        )
        .route(
            "/admin/accounts/{id}/refresh",
            post(federation::checks::refresh),
        )
        .route(
            "/admin/accounts/{id}/authorization",
            get(federation::checks::status)
                .put(federation::checks::bind_direct)
                .delete(federation::checks::disconnect),
        )
        .route(
            "/public/documents/{id}/image",
            get(control::publication::document_image),
        )
        .route(
            "/admin/accounts/{id}/reset-credit",
            get(federation::resets::get).post(federation::resets::redeem),
        )
        .route("/public/content", get(control::publication::content))
        .route("/public/site", get(identity::public_site))
        .route(
            "/me",
            get(identity::current_user).patch(accounts::update_profile),
        )
        .route("/me/password", post(accounts::change_password))
        .route("/me/identities/{provider}", delete(accounts::unlink))
        .route("/email/invitations/check", post(accounts::check_invitation))
        .route("/email/requests", post(accounts::request_email))
        .route("/email/confirm", post(accounts::confirm_email))
        .route("/sessions/verify", post(accounts::verify_session))
        .route("/me/identities", get(federation::identities))
        .route(
            "/sessions",
            post(identity::create_session).delete(accounts::end_all),
        )
        .route("/sessions/refresh", post(identity::refresh_session))
        .route("/sessions/current", delete(identity::end_session))
        .route("/keys", get(identity::list_keys).post(identity::create_key))
        .route(
            "/keys/{id}",
            get(identity::get_key)
                .patch(identity::update_key)
                .delete(identity::revoke_key),
        )
        .route("/capabilities", get(catalog::capabilities))
        .route(
            "/admin/groups",
            get(catalog::list_groups).post(catalog::create_group),
        )
        .route(
            "/admin/accounts",
            get(catalog::list_accounts).post(catalog::create_account),
        )
        .route(
            "/admin/accounts/{id}",
            get(catalog::get_account).patch(catalog::update_account),
        )
        .route(
            "/admin/settings/{section}",
            get(control::settings::get_settings).patch(control::settings::update_settings),
        )
        .route(
            "/admin/accounts/batch-preview",
            post(catalog::preview_accounts),
        )
        .route("/admin/accounts/batches", post(catalog::change_accounts))
        .route("/admin/orders", get(commerce::list_admin_orders))
        .route(
            "/admin/orders/{id}/fulfill",
            post(commerce::retry_fulfillment),
        )
        .route(
            "/admin/accounts/{id}/limits",
            get(control::finance::account_limits),
        )
        .route("/admin/limits", post(control::finance::create_limit))
        .route(
            "/admin/accounts/{id}/limits/{limit}/reset",
            post(control::finance::reset_account_limit),
        )
        .route(
            "/admin/users/{id}/permissions",
            axum::routing::put(identity::set_permissions),
        )
        .route("/admin/prices", post(pricing::create_price))
        .route("/admin/routes/preview", post(pricing::preview_route))
        .route("/admin/prices/preview", post(pricing::preview_price))
        .route(
            "/admin/wallets/{id}/rebuild",
            post(control::finance::rebuild),
        )
        .route("/admin/operations/archive", post(control::finance::archive))
        .route("/operations/{id}", get(control::get_operation))
        .route(
            "/orders/{id}/refund-requests",
            post(commerce::request_refund),
        )
        .route("/admin/orders/{id}/refunds", get(commerce::pending_refunds))
        .route("/admin/refunds", post(commerce::approve_refund))
        .route("/orders", post(commerce::create_order))
        .route("/orders/{id}/wechat", post(payment::wechat_start))
        .route("/wechat/payment/callback", get(payment::wechat_callback))
        .route("/orders/{id}", get(commerce::get_order))
        .route("/orders/{id}/cancel", post(commerce::cancel_order))
        .route("/orders/{id}/confirm", post(commerce::confirm_order))
        .route("/wallet", get(commerce::wallet))
        .route("/usage", get(usage::list_usage))
        .route("/calls/{id}", get(usage::get_call))
        .route(
            "/admin/subscriptions",
            get(control::subscriptions::admin).post(control::subscriptions::grant_subscription),
        )
        .route("/admin/reconciliation", get(control::finance::reconcile))
        .route("/notices", get(control::finance::notices))
        .route(
            "/admin/reconciliation/windows",
            get(control::finance::windows),
        )
        .route(
            "/admin/windows/{id}/rebuild",
            post(control::finance::rebuild_window),
        )
        .route("/admin/adjustments", post(commerce::adjust_balance))
        .route("/subscriptions", get(control::subscriptions::list))
        .route(
            "/admin/subscriptions/{id}",
            put(control::subscriptions::set),
        )
        .route("/admin/calls/{id}", get(usage::diagnose_call))
        .route("/admin/reviews", get(usage::list_reviews))
        .route("/admin/reviews/{id}/resolve", post(usage::resolve_review));
    #[cfg(feature = "fixtures")]
    let control = control.route("/orders/{id}/notice", post(commerce::simulate_notice));
    let control = control
        .with_state::<Services>(app.clone())
        .merge(group_policy)
        .route_layer(middleware::from_fn_with_state(
            String::from_ref(&app),
            api::http::boundary::origin,
        ));
    let routes = Router::new()
        .merge(av::routes())
        .route(
            "/v1/images/edits",
            post(images::api::edit).layer(DefaultBodyLimit::max(8 * 1024 * 1024 + 16384)),
        )
        .route("/v1/images/generations", post(images::api::sync))
        .route("/v1/images/generations/async", post(images::api::create))
        .route(
            "/v1/images/batches/{id}",
            get(images::api::batch).delete(images::api::batch),
        )
        .route("/v1/images/batches/{id}/cancel", post(images::api::batch))
        .route("/v1/images/batches/{id}/content", get(images::api::archive))
        .route(
            "/v1/images/tasks/{id}",
            get(images::api::task).delete(images::api::task),
        )
        .route("/v1/images/tasks/{id}/cancel", post(images::api::task))
        .route("/v1/images/tasks/{id}/content", get(images::api::content));
    #[cfg(feature = "fixtures")]
    let routes = routes.route(
        "/payments/simulated/notify",
        post(payment::receive).layer(DefaultBodyLimit::max(2048)),
    );
    let responses = Router::new()
        .route("/alpha/search", post(inference::search::alpha))
        .route("/responses/compact", post(inference::history::compact))
        .route("/models", get(inference::models::list))
        .route("/models/{model}", get(inference::models::get))
        .route(
            "/responses",
            post(inference::responses).get(inference::socket::responses),
        );
    let openai = responses
        .clone()
        .route("/web_search", post(inference::search::search))
        .route("/x_search", post(inference::search::search))
        .route("/chat/completions", post(inference::infer));
    routes
        .merge(mcp::routes())
        .nest("/api/v2", control)
        .nest("/backend-api/codex", responses)
        .nest("/v1", openai.clone())
        .merge(openai)
        .route(
            "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent",
            get(inference::socket::live),
        )
        .route(
            "/v1/responses/input_tokens",
            post(inference::models::response_tokens),
        )
        .route("/v1/messages/count_tokens", post(inference::models::count))
        .route("/v1/messages", post(inference::messages))
        .route("/v1/embeddings", post(inference::models::embed))
        .route("/v1beta/models", get(inference::models::list))
        .route(
            "/v1beta/models/{model}",
            get(inference::models::get).post(inference::models::generate),
        )
        .route("/v1/usage", get(inference::usage))
        .route("/antigravity/models", get(inference::models::list))
        .route("/antigravity/v1/models", get(inference::models::list))
        .route("/antigravity/v1/usage", get(inference::usage))
        .route("/antigravity/v1/messages", post(inference::messages))
        .route(
            "/antigravity/v1/messages/count_tokens",
            post(inference::models::count),
        )
        .route("/antigravity/v1beta/models", get(inference::models::list))
        .route(
            "/antigravity/v1beta/models/{model}",
            get(inference::models::get).post(inference::models::generate),
        )
        .route("/v1/systemone", post(inference::system_one))
        .route("/v1beta/interactions", post(inference::objects::interact))
        .route(
            "/v1beta/cachedContents",
            post(inference::objects::create).get(inference::objects::list),
        )
        .route(
            "/v1beta/cachedContents/{id}",
            get(inference::objects::read)
                .patch(inference::objects::update)
                .delete(inference::objects::read),
        )
        .merge(notices)
        .route("/health/ready", get(health::ready))
        .route("/health/live", get(|| async { "ok" }))
        .fallback(assets::serve)
        .layer(DefaultBodyLimit::max(boundary::BODY_LIMIT))
        .layer(middleware::from_fn_with_state(
            app.clone(),
            boundary::enforce,
        ))
        .layer(middleware::from_fn_with_state(
            api::http::boundary::Context {
                rejections: FromRef::from_ref(&app),
                record: api::http::request_log::record,
            },
            api::http::boundary::context,
        ))
        .with_state(app)
}
