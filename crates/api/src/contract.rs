use crate::http::control::receipts::__path_get_operation;
use std::collections::BTreeMap;
use utoipa::{OpenApi as _, openapi::OpenApi};

fn complete(mut api: OpenApi, meters: BTreeMap<&str, serde_json::Value>) -> OpenApi {
    let profiles: BTreeMap<_, _> = [
        "chat",
        "responses",
        "messages",
        "embeddings",
        "systemone",
        "generateContent",
        "images",
        "live",
    ]
    .into_iter()
    .filter_map(|name| crate::http::profiles::profiles(name).map(|profile| (name, profile)))
    .collect();
    let extensions = api.extensions.get_or_insert_with(Default::default);
    extensions.insert("x-input-profiles".into(), serde_json::json!(profiles));
    extensions.insert("x-operation-meters".into(), serde_json::json!(meters));
    api
}

pub fn export(mut openapi: OpenApi) -> OpenApi {
    openapi.merge(ControlApi::openapi());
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
    complete(openapi, meters)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(
    crate::http::payment::wechat::wechat_start,
    crate::http::control::templates::get,
    crate::http::control::templates::probe,
    crate::http::control::templates::save,
    crate::http::control::templates::preview,
    crate::http::control::templates::restore,
    crate::http::control::audit::list,
    crate::http::control::audit::get,
    crate::http::control::audit::policy,
    crate::http::control::audit::update_policy,
    crate::http::control::audit::compliance,
    crate::http::control::audit::confirm,
    crate::http::control::sessions::current_user,
    crate::http::control::sessions::create_session,
    crate::http::control::sessions::refresh_session,
    crate::http::control::sessions::end_session,
    crate::http::control::subscriptions::list,
    crate::http::control::subscriptions::admin,
    crate::http::control::subscriptions::set,
    crate::http::control::subscriptions::grant_subscription,
    crate::http::control::adjustments::adjust_balance,
    get_operation,
))]
struct ControlApi;
