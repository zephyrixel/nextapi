use application::write::WriteMeta;
use axum::http::HeaderMap;
use serde::Serialize;

use super::{error::Error, session::digest};

pub fn metadata(
    headers: &HeaderMap,
    target: Option<i64>,
    body: &impl Serialize,
) -> Result<WriteMeta, Error> {
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty() && s.len() <= 128)
        .ok_or(Error::InvalidInput)?
        .to_owned();
    let precondition = headers.get("if-match").map(|h| h.as_bytes());
    fingerprint(key, precondition, target, body)
}

/// Fingerprint the original precondition bytes. MCP uses the canonical quoted revision.
pub fn fingerprint(
    key: String,
    precondition: Option<&[u8]>,
    target: Option<i64>,
    body: &impl Serialize,
) -> Result<WriteMeta, Error> {
    let digest =
        digest(serde_json::to_vec(&(target, precondition, body)).map_err(|_| Error::InvalidInput)?);
    Ok(WriteMeta::console(key, digest))
}
pub fn revision(headers: &HeaderMap) -> Result<i64, Error> {
    let tag = headers
        .get("if-match")
        .ok_or(Error::PreconditionRequired)?
        .to_str()
        .map_err(|_| Error::InvalidInput)?;
    id(tag
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or(Error::InvalidInput)?)
}
pub fn id(value: &str) -> Result<i64, Error> {
    value
        .parse::<i64>()
        .ok()
        .filter(|&v| v > 0)
        .ok_or(Error::InvalidInput)
}

pub fn text(value: String) -> Result<String, Error> {
    if value.trim().is_empty() || value.len() > 128 {
        return Err(Error::InvalidInput);
    }
    Ok(value)
}
