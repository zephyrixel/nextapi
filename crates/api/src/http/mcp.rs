use axum::{
    Json,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

pub const PROTOCOLS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

#[derive(Deserialize)]
pub struct Message {
    pub jsonrpc: String,
    pub method: String,
    pub id: Option<Value>,
    #[serde(default)]
    pub params: Value,
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (kind, token) = headers
        .get("authorization")?
        .to_str()
        .ok()?
        .split_once(' ')?;
    (kind.eq_ignore_ascii_case("bearer")
        && !token.is_empty()
        && headers.get_all("authorization").iter().count() == 1)
        .then_some(token)
}

pub fn challenge(site_origin: &str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(
            "www-authenticate",
            format!("Bearer resource_metadata=\"{site_origin}/.well-known/oauth-protected-resource/api/v2/mcp\""),
        )],
    ).into_response()
}

pub fn rpc_error(id: Value, code: i32, message: &str) -> Response {
    Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})).into_response()
}
