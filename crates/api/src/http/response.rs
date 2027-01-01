use axum::{
    Json,
    response::{IntoResponse, Response},
};
use serde::Serialize;

pub fn tagged(revision: &str, value: impl Serialize) -> Response {
    ([("etag", format!(r#""{revision}""#))], Json(value)).into_response()
}
