use std::collections::BTreeMap;
use utoipa::openapi::OpenApi;

pub fn complete(mut api: OpenApi, meters: BTreeMap<&str, serde_json::Value>) -> OpenApi {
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
