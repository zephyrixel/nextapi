//! Declarative control-plane contract. The operation names are the TypeScript client keys.
pub mod catalog;
pub mod commerce;
pub mod identity;
pub mod pricing;
pub mod settings;
pub mod usage;
use super::dto::{ErrorEnvelope, OperationView};
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(paths(
    identity::public_site,
    identity::current_user,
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
    catalog::preview_accounts,
    catalog::change_accounts,
    pricing::create_price,
    pricing::preview_route,
    pricing::preview_price,
    commerce::create_order,
    commerce::get_order,
    usage::list_usage,
    usage::get_call,
    usage::list_subscriptions,
    usage::diagnose_call,
    commerce::adjust_balance,
    commerce::request_refund,
    commerce::approve_refund,
    commerce::retry_fulfillment,
    settings::get_settings,
    settings::update_settings,
    commerce::list_admin_orders,
    get_operation,
    usage::list_reviews,
    usage::resolve_review,
))]
pub struct ControlApi;

#[derive(serde::Deserialize, utoipa::IntoParams)]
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
    _id: String,
    _operation: String,
) -> Result<OperationView, ErrorEnvelope> {
    todo!()
}
