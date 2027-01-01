use super::dto::*;
use access::Actor;
use application::write::{AuthenticatedWrite, WriteMeta};
pub(crate) use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use rand::{Rng, rngs::OsRng};
use serde::Serialize;
use storage::StorageError;

pub type Result<T, E = ErrorCode> = std::result::Result<T, E>;
impl From<access::Denial> for ErrorCode {
    fn from(_: access::Denial) -> Self {
        Self::Forbidden
    }
}

impl From<core_types::IdError> for ErrorCode {
    fn from(_: core_types::IdError) -> Self {
        Self::InvalidInput
    }
}

impl From<application::write::Failure> for ErrorCode {
    fn from(failure: application::write::Failure) -> Self {
        api::http::error::Error::from(failure).into()
    }
}

impl From<StorageError> for ErrorCode {
    fn from(err: StorageError) -> Self {
        api::http::error::Error::from(application::write::Failure::from(err)).into()
    }
}
impl IntoResponse for ErrorCode {
    fn into_response(self) -> Response {
        use api::http::error::Error;
        let error = match self {
            Self::InvalidInput => Error::InvalidInput,
            Self::Unauthenticated => Error::Unauthenticated,
            Self::Forbidden => Error::Forbidden,
            Self::NotFound => Error::NotFound,
            Self::Conflict => Error::Conflict,
            Self::RevisionMismatch => Error::RevisionMismatch,
            Self::Unsatisfied => Error::Unsatisfied,
            Self::PreconditionRequired => Error::PreconditionRequired,
            Self::RateLimited => Error::RateLimited,
            Self::Capacity => Error::Capacity,
            Self::Upstream => Error::Upstream,
            Self::Unavailable => Error::Unavailable,
            Self::Timeout => Error::Timeout,
        };
        error.into_response()
    }
}

pub fn random_value() -> String {
    hex::encode(OsRng.r#gen::<[u8; 32]>())
}
pub use api::http::session::digest;

pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>> {
    api::http::session::cookie(headers, name).map_err(Into::into)
}

pub fn session_digest(headers: &HeaderMap) -> Result<Vec<u8>> {
    api::http::session::session_digest(headers).map_err(Into::into)
}
pub use api::http::session::{Admin, User};

pub fn authenticated_write(
    actor: &Actor,
    headers: &HeaderMap,
    target: Option<i64>,
    body: &impl Serialize,
) -> Result<AuthenticatedWrite> {
    Ok(api::http::write::authenticated(
        actor, headers, target, body,
    )?)
}

pub use api::http::write::WriteRequest;

pub fn write_metadata(
    headers: &HeaderMap,
    target: Option<i64>,
    body: &impl Serialize,
) -> Result<WriteMeta> {
    Ok(api::http::write::metadata(headers, target, body)?)
}

pub fn revision(headers: &HeaderMap) -> Result<i64> {
    api::http::write::revision(headers).map_err(Into::into)
}

pub fn tagged(rev: &str, value: impl Serialize) -> Response {
    ([("etag", format!("\"{rev}\""))], Json(value)).into_response()
}
pub fn id(value: &str) -> Result<i64> {
    api::http::write::id(value).map_err(Into::into)
}
pub fn typed_id<T: TryFrom<i64, Error = core_types::IdError>>(value: &str) -> Result<T> {
    id(value)?.try_into().map_err(Into::into)
}
pub fn typed_ids<T: TryFrom<i64, Error = core_types::IdError>>(
    values: &[String],
) -> Result<Vec<T>> {
    values.iter().map(|s| typed_id(s)).collect()
}
pub fn ids(values: &[String]) -> Result<Vec<i64>> {
    values.iter().map(|s| id(s)).collect()
}
pub fn text(value: String) -> Result<String> {
    api::http::write::text(value).map_err(Into::into)
}
pub fn instant(value: &str) -> Result<DateTime<Utc>> {
    parse_instant(value)?;
    value.parse().map_err(|_| ErrorCode::InvalidInput)
}
pub fn money(amount: String) -> Money {
    Money {
        amount,
        currency: "USD".into(),
    }
}
pub fn cursor_page<T>(rows: impl Iterator<Item = T>, key: impl Fn(&T) -> &String) -> Json<Page<T>> {
    Json(Page::with_cursor(rows, 50, |row| key(row).clone()))
}

pub fn page<T>(items: impl IntoIterator<Item = T>) -> Json<Page<T>> {
    Json(items.into_iter().collect())
}

pub fn amount(money: Money) -> Result<core_types::Amount> {
    Ok(api::http::dto::usd_amount(money)?)
}

impl From<api::http::error::Error> for ErrorCode {
    fn from(error: api::http::error::Error) -> Self {
        use api::http::error::Error;
        match error {
            Error::InvalidInput => Self::InvalidInput,
            Error::Unauthenticated => Self::Unauthenticated,
            Error::Forbidden => Self::Forbidden,
            Error::NotFound => Self::NotFound,
            Error::Conflict => Self::Conflict,
            Error::RevisionMismatch => Self::RevisionMismatch,
            Error::Unsatisfied => Self::Unsatisfied,
            Error::PreconditionRequired => Self::PreconditionRequired,
            Error::RateLimited => Self::RateLimited,
            Error::Unavailable => Self::Unavailable,
            Error::Capacity => Self::Capacity,
            Error::Timeout => Self::Timeout,
            Error::Upstream => Self::Upstream,
        }
    }
}

impl From<runtime::Error> for ErrorCode {
    fn from(error: runtime::Error) -> Self {
        use runtime::Error;
        match error {
            Error::InvalidInput => Self::InvalidInput,
            Error::Unauthenticated => Self::Unauthenticated,
            Error::Forbidden => Self::Forbidden,
            Error::NotFound => Self::NotFound,
            Error::Conflict => Self::Conflict,
            Error::RevisionMismatch => Self::RevisionMismatch,
            Error::Unsatisfied => Self::Unsatisfied,
            Error::RateLimited => Self::RateLimited,
            Error::Capacity => Self::Capacity,
            Error::Upstream => Self::Upstream,
            Error::Unavailable => Self::Unavailable,
            Error::Timeout => Self::Timeout,
        }
    }
}

impl From<runtime::sealing::Error> for ErrorCode {
    fn from(error: runtime::sealing::Error) -> Self {
        runtime::Error::from(error).into()
    }
}

pub(super) fn media_error(error: runtime::Error) -> api::http::error::Error {
    use api::http::error::Error;
    match error {
        runtime::Error::InvalidInput => Error::InvalidInput,
        _ => Error::Unavailable,
    }
}
