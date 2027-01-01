//! Control handlers and the forward contract for later milestones. The operation names are the TypeScript client keys.
pub mod accounts;
pub mod factors;
pub mod governance;
pub mod identity;
pub mod monitor;
pub mod notifications;

pub mod proxies;
use api::http::control::{pricing, tariffs};
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(paths(
    tariffs::tariff,
    tariffs::change_tariff,
    api::http::control::profiles::profiles,
    api::http::control::profiles::save_profiles,
    api::http::control::candidates::candidates,
    api::http::health::ingress,
    monitor::monitor,
    monitor::policy,
    monitor::sync,
    super::images::console::list,
    super::images::console::create,
    super::images::console::change,
    super::images::console::download,
    api::http::control::site::public_content,
    accounts::domain,
    accounts::check_promotion,
    accounts::bind,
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
    super::federation::checks::check,
    super::federation::checks::status,
    super::federation::checks::refresh,
    super::federation::checks::refresh_batch,
    super::federation::checks::disconnect,
    pricing::create_price,
    pricing::preview_route,
    pricing::preview_price,
    api::http::control::settings::get_settings,
    api::http::control::settings::update_settings,
))]
pub struct RemainingControlApi;
