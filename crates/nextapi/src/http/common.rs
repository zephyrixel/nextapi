use super::dto::*;
use access::Actor;
pub(crate) use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use axum::{extract::FromRequestParts, http::request::Parts};
use chrono::{DateTime, Utc};
use rand::{Rng, rngs::OsRng};
use serde::Serialize;
use storage::{
    StorageError,
    pg::{Command, Operation},
};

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
        let retry = matches!(self, Self::RateLimited).then_some(60);
        self.response(retry)
    }
}

impl ErrorCode {
    pub(crate) fn response(self, retry_after: Option<u32>) -> Response {
        use ErrorCode::*;
        let status = match self {
            InvalidInput => StatusCode::BAD_REQUEST,
            Unauthenticated => StatusCode::UNAUTHORIZED,
            Forbidden => StatusCode::FORBIDDEN,
            NotFound => StatusCode::NOT_FOUND,
            Conflict => StatusCode::CONFLICT,
            RevisionMismatch => StatusCode::PRECONDITION_FAILED,
            Unsatisfied => StatusCode::UNPROCESSABLE_ENTITY,
            PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            RateLimited | Capacity => StatusCode::TOO_MANY_REQUESTS,
            Upstream => StatusCode::BAD_GATEWAY,
            Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            Timeout => StatusCode::GATEWAY_TIMEOUT,
        };
        api::http::error::response(self, status, retry_after)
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
pub struct User(pub Actor);
pub struct Admin(pub Actor);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = ErrorCode;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        let session = parts
            .extensions
            .get::<api::http::session::Session>()
            .ok_or(ErrorCode::Unavailable)?
            .clone();
        Ok(Self(session.user(parts).await?))
    }
}
impl<S: Send + Sync> FromRequestParts<S> for Admin {
    type Rejection = ErrorCode;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        let session = parts
            .extensions
            .get::<api::http::session::Session>()
            .ok_or(ErrorCode::Unavailable)?
            .clone();
        Ok(Self(session.admin(parts).await?))
    }
}

pub fn command(
    actor: &Actor,
    headers: &HeaderMap,
    action: &'static str,
    target: Option<i64>,
    body: &impl Serialize,
) -> Result<Command> {
    WriteRequest::console(actor, headers).command(action, target, body)
}

pub fn invocation_command(
    i: &gateway::chat::Invocation,
    headers: &HeaderMap,
    action: &'static str,
    target: Option<i64>,
    body: &impl Serialize,
) -> Result<Command> {
    Ok(operation(headers, target, body)?.invocation(i, action, target))
}

/// The panel and MCP share material construction and command fingerprints.
pub(crate) struct WriteRequest<'a> {
    pub actor: &'a Actor,
    source: WriteSource<'a>,
}

enum WriteSource<'a> {
    Console(&'a HeaderMap),
    Delegated {
        key: Option<String>,
        revision: Option<i64>,
        binding: access::delegation::Binding,
    },
}

impl<'a> WriteRequest<'a> {
    pub fn console(actor: &'a Actor, headers: &'a HeaderMap) -> Self {
        Self {
            actor,
            source: WriteSource::Console(headers),
        }
    }

    pub fn delegated(
        actor: &'a Actor,
        key: Option<String>,
        revision: Option<i64>,
        binding: access::delegation::Binding,
    ) -> Self {
        Self {
            actor,
            source: WriteSource::Delegated {
                key,
                revision,
                binding,
            },
        }
    }

    pub fn revision(&self) -> Result<i64> {
        match &self.source {
            WriteSource::Console(headers) => revision(headers),
            WriteSource::Delegated { revision, .. } => {
                revision.ok_or(ErrorCode::PreconditionRequired)
            }
        }
    }

    pub fn metadata(
        self,
        target: Option<i64>,
        body: &impl Serialize,
    ) -> Result<application::write::WriteMeta> {
        match self.source {
            WriteSource::Console(headers) => Ok(api::http::write::metadata(headers, target, body)?),
            WriteSource::Delegated {
                key,
                revision,
                binding,
            } => {
                let key = key
                    .filter(|value| {
                        value
                            .bytes()
                            .all(|byte| (32..=126).contains(&byte) || byte == b'\t')
                    })
                    .ok_or(ErrorCode::InvalidInput)?;
                let tag = revision.map(|n| format!("\"{n}\""));
                Ok(api::http::write::fingerprint(
                    key,
                    tag.as_deref().map(str::as_bytes),
                    target,
                    body,
                )?
                .delegated(binding))
            }
        }
    }

    pub fn operation(self, target: Option<i64>, body: &impl Serialize) -> Result<Operation> {
        Ok(self.metadata(target, body)?.into())
    }

    pub fn command(
        self,
        action: &'static str,
        target: Option<i64>,
        body: &impl Serialize,
    ) -> Result<Command> {
        let actor = self.actor;
        Ok(self.operation(target, body)?.by(actor, action, target))
    }
}

pub fn operation(
    headers: &HeaderMap,
    target: Option<i64>,
    body: &impl Serialize,
) -> Result<Operation> {
    Ok(api::http::write::metadata(headers, target, body)?.into())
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
    if value.trim().is_empty() || value.len() > 128 {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(value)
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
pub fn cursor_page<T>(
    mut rows: impl Iterator<Item = T>,
    key: impl Fn(&T) -> &String,
) -> Json<Page<T>> {
    let mut result = page(rows.by_ref().take(50));
    if rows.next().is_some() {
        result.next_cursor = result.items.last().map(key).cloned();
    }
    result
}

impl<T> FromIterator<T> for Page<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        Self {
            items: items.into_iter().collect(),
            next_cursor: None,
            as_of: Utc::now().to_rfc3339(),
        }
    }
}

pub fn page<T>(items: impl IntoIterator<Item = T>) -> Json<Page<T>> {
    Json(items.into_iter().collect())
}

pub fn amount(money: Money) -> Result<core_types::Amount> {
    if money.currency != "USD" {
        return Err(ErrorCode::InvalidInput);
    }
    ledger::charge::usd(&money.amount).map_err(|_| ErrorCode::InvalidInput)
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
