//! Control handlers and the forward contract for later milestones. The operation names are the TypeScript client keys.
pub mod accounts;
pub mod audit;
pub mod catalog;
pub mod commerce;
pub mod community;
pub mod dispatch;
pub mod factors;
pub mod finance;
pub mod governance;
pub mod identity;
pub mod members;
pub mod metrics;
pub mod moderation;
pub mod monitor;
pub mod notifications;
pub mod overview;
pub mod passkeys;
pub mod referrals;

pub mod operations;
pub mod products;
pub mod promotions;
pub mod proxies;
pub mod publication;
pub mod signals;
pub mod stores;
pub mod subscriptions;
pub mod templates;
pub mod usage;
use super::{
    common::*,
    dto::{ErrorEnvelope, OperationView, Reference},
};
use api::http::control::{pricing, tariffs};
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(paths(
    moderation::status,
    moderation::probe,
    moderation::publish,
    moderation::preview,
    moderation::events,
    moderation::action,
    operations::traffic,
    operations::rebuild,
    operations::policy,
    operations::update,
    operations::level,
    operations::set_level,
    operations::reports,
    operations::subscribe,
    operations::test,
    operations::backup_status,
    operations::request_backup,
    operations::preview,
    operations::jobs,
    operations::clean,
    operations::cancel,
    operations::templates,
    operations::save,
    operations::impact,
    operations::apply,
    tariffs::tariff,
    tariffs::change_tariff,
    referrals::mine,
    referrals::transfer,
    referrals::list,
    referrals::rules,
    referrals::payout,
    api::http::control::profiles::profiles,
    api::http::control::profiles::save_profiles,
    api::http::control::candidates::candidates,
    api::http::health::ingress,
    super::payment::wechat_start,
    monitor::monitor,
    monitor::policy,
    monitor::sync,
    dispatch::get,
    dispatch::set,
    dispatch::factors,
    dispatch::rebuild,
    signals::inbox,
    signals::failure,
    members::create,
    members::change,
    members::rename,
    members::delete,
    members::identities,
    metrics::metrics,
    metrics::visibility,
    metrics::disable,
    signals::failures,
    signals::availability,
    signals::traffic,
    signals::alerts,
    signals::set,
    signals::acknowledge,
    super::images::console::list,
    super::images::console::create,
    super::images::console::change,
    super::images::console::download,
    stores::stores,
    stores::set_store,
    stores::test_store,
    templates::get,
    proxies::list,
    proxies::save,
    proxies::remove,
    proxies::clear,
    templates::probe,
    templates::save,
    templates::preview,
    templates::restore,
    products::publish,
    products::list,
    api::http::control::site::public_content,
    promotions::list,
    promotions::get,
    promotions::uses,
    promotions::create,
    promotions::edit,
    promotions::retire,
    accounts::domain,
    accounts::check_promotion,
    accounts::bind,
    metrics::events,
    factors::status,
    factors::configure,
    accounts::check_invitation,
    accounts::request_email,
    accounts::confirm_email,
    accounts::verify_session,
    accounts::end_all,
    accounts::change_password,
    accounts::update_profile,
    accounts::unlink,
    api::http::control::overview::workspace,
    api::http::control::overview::operations,
    api::http::control::overview::activity,
    api::http::control::overview::users,
    overview::set_status,
    overview::set_rpm,
    community::list,
    community::published,
    community::publish,
    community::edit,
    community::withdraw,
    community::read,
    community::batch,
    community::stats,
    community::issue,
    community::vouchers,
    community::export_vouchers,
    community::redemptions,
    community::redeem,
    community::revoke,
    audit::list,
    audit::get,
    audit::policy,
    audit::update_policy,
    audit::compliance,
    audit::confirm,
    super::federation::options::list,
    super::federation::start,
    super::federation::identities,
    super::federation::checks::check,
    super::federation::checks::status,
    super::federation::resets::get,
    super::federation::resets::redeem,
    super::federation::checks::refresh,
    super::federation::checks::refresh_batch,
    super::federation::checks::disconnect,
    identity::public_site,
    identity::current_user,
    identity::set_permissions,
    catalog::capabilities,
    identity::create_session,
    identity::refresh_session,
    identity::end_session,
    identity::list_keys,
    identity::create_key,
    identity::get_key,
    identity::update_key,
    identity::revoke_key,
    catalog::list_groups,
    catalog::create_group,
    catalog::list_accounts,
    catalog::create_account,
    catalog::update_account,
    catalog::get_account,
    catalog::preview_accounts,
    catalog::change_accounts,
    pricing::create_price,
    pricing::preview_route,
    pricing::preview_price,
    commerce::create_order,
    commerce::get_order,
    commerce::wallet,
    commerce::confirm_order,
    commerce::cancel_order,
    usage::list_usage,
    usage::get_call,
    subscriptions::list,
    subscriptions::admin,
    subscriptions::set,
    subscriptions::grant_subscription,
    finance::account_limits,
    finance::create_limit,
    finance::reset_account_limit,
    finance::reconcile,
    finance::notices,
    finance::windows,
    finance::rebuild_window,
    finance::archive,
    finance::rebuild,
    usage::diagnose_call,
    commerce::adjust_balance,
    commerce::request_refund,
    commerce::pending_refunds,
    commerce::approve_refund,
    commerce::retry_fulfillment,
    api::http::control::settings::get_settings,
    api::http::control::settings::update_settings,
    commerce::list_admin_orders,
    get_operation,
    usage::list_reviews,
    usage::resolve_review,
))]
pub struct ControlApi;

#[derive(serde::Deserialize, serde::Serialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    pub cursor: Option<String>,
    pub limit: Option<u32>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub group_id: Option<String>,
    pub model: Option<String>,
    pub status: Option<String>,
}

#[derive(serde::Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CapabilityQuery {
    pub group_id: Option<String>,
    pub operation: Option<String>,
}

#[utoipa::path(
    get, path = "/api/v2/operations/{id}", operation_id = "getOperation",
    params(("id" = String, Path), ("operation" = String, Query)),
    responses(
        (status = 200, body = OperationView),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_operation(
    State(results): State<storage::PgOperationResults>,
    User(actor): User,
    Path(id): Path<String>,
    Query(q): Query<OperationQuery>,
) -> Result<Json<OperationView>> {
    let resource = results
        .operation(actor.id.try_into()?, &q.operation, &id)
        .await?;
    Ok(Json(OperationView {
        id,
        operation: q.operation,
        status: "committed".into(),
        resource: Some(Reference {
            id: resource.to_string(),
            revision: "1".into(),
        }),
    }))
}
#[derive(serde::Deserialize)]
pub struct OperationQuery {
    operation: String,
}
