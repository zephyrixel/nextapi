use axum::{
    Json,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use headers::{ETag, HeaderMapExt, IfNoneMatch};
use serde::Serialize;

pub(super) fn etag(revision: &str) -> ETag {
    format!(r#""{revision}""#)
        .parse()
        .expect("numeric revision or hex digest")
}

pub fn tagged(revision: &str, value: impl Serialize) -> Response {
    let mut reply = Json(value).into_response();
    reply.headers_mut().typed_insert(etag(revision));
    reply
}

pub fn conditional(headers: &HeaderMap, revision: &str, value: impl Serialize) -> Response {
    let tag = etag(revision);
    let mut reply = if headers
        .typed_get::<IfNoneMatch>()
        .is_some_and(|condition| !condition.precondition_passes(&tag))
    {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        Json(value).into_response()
    };
    reply.headers_mut().typed_insert(tag);
    reply
}
