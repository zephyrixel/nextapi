use super::dto::*;
pub(crate) use crate::Services;
use access::Actor;
pub(crate) use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use axum::{
    body::HttpBody,
    extract::{FromRequestParts, Request},
    http::{Version, request::Parts},
    middleware::Next,
};
use chrono::{DateTime, Utc};
use rand::{Rng, rngs::OsRng};
use serde::Serialize;
use sha2::{Digest, Sha256};
use storage::{
    StorageError,
    pg::{Command, Operation},
};

crate::substate! {
    UserAccess {
        identity: storage::PgIdentity,
        integrations: crate::integrations::Configured,
        waiting: std::sync::Arc<storage::RedisWaitRoom>,
    }
}
pub type Result<T, E = ErrorCode> = std::result::Result<T, E>;
tokio::task_local! {static REQUEST_ID:String;}

pub async fn context(
    State(rejections): State<std::sync::Arc<crate::http::Rejections>>,
    req: Request,
    next: Next,
) -> Response {
    let id = rand::random::<u64>();
    let started = std::time::Instant::now();
    let request_id = id.to_string();
    REQUEST_ID
        .scope(request_id.clone(), async move {
            let payment_callback = req.uri().path().starts_with("/payments/");
            let protocol=req.uri().path().starts_with("/api/v2/mcp");
            let gemini = req.uri().path().starts_with("/v1beta/") || req.uri().path().starts_with("/antigravity/v1beta/");
            let messages = req.uri().path().starts_with("/v1/messages") || req.uri().path().starts_with("/antigravity/v1/messages");
            let http1_body = req.version() == Version::HTTP_11 && !req.body().is_end_stream();
            let mut res = next.run(req).await;
            if !payment_callback && !protocol
                && res.status().is_client_error()
                && !res.headers().contains_key("x-request-id")
                && !res.headers().contains_key("x-call-id")
            {
                let code = if res.status() == StatusCode::NOT_FOUND {
                    ErrorCode::NotFound
                } else {
                    ErrorCode::InvalidInput
                };
                let status = res.status();
                res = code.into_response();
                if matches!(
                    status,
                    StatusCode::METHOD_NOT_ALLOWED
                        | StatusCode::PAYLOAD_TOO_LARGE
                        | StatusCode::UNSUPPORTED_MEDIA_TYPE
                ) {
                    *res.status_mut() = status
                }
            }
            if !payment_callback
                && res.status().is_client_error()
                && !res.headers().contains_key("x-call-id")
            {
                rejections.record(res.status());
                // A header rejection can leave an unread HTTP/1.1 request body.
                // Tell the client before it attempts to reuse this connection.
                if http1_body {
                    res.headers_mut().insert("connection", axum::http::HeaderValue::from_static("close"));
                }
            }
            if (gemini || messages) && (res.status().is_client_error() || res.status().is_server_error()) {
                let status = res.status();
                let (kind, google) = match status.as_u16() {
                    401 => ("authentication_error", "UNAUTHENTICATED"),
                    403 => ("permission_error","PERMISSION_DENIED"),
                    404 => ("not_found_error","NOT_FOUND"),
                    413 => ("request_too_large","INVALID_ARGUMENT"),
                    429 => ("rate_limit_error","RESOURCE_EXHAUSTED"),
                    503 => ("overloaded_error","UNAVAILABLE"),
                    504 => ("api_error","DEADLINE_EXCEEDED"),
                    400..500 => ("invalid_request_error","INVALID_ARGUMENT"),
                    _ => ("api_error","INTERNAL"),
                };
                let message = status.canonical_reason().unwrap_or("Request failed");
                let body = if gemini {
                    serde_json::json!({"error":{"code":status.as_u16(),"message":message,"status":google}})
                } else {
                    serde_json::json!({"type":"error","error":{"type":kind,"message":message},"request_id":request_id})
                };
                res.headers_mut().remove("content-length");
                res.headers_mut().insert("content-type",axum::http::HeaderValue::from_static("application/json"));
                *res.body_mut() = axum::body::Body::from(body.to_string());
            }
            crate::operations::record(id,res.status().as_u16(),started);
            let headers = res.headers_mut();
            headers.insert("x-request-id", id.into());
            for (name, value) in [
                ("cache-control", "no-store"),
                ("x-content-type-options", "nosniff"),
                ("referrer-policy", "no-referrer"),
                ("x-frame-options", "DENY"),
                (
                    "content-security-policy",
                    "base-uri 'self'; object-src 'none'; frame-ancestors 'none'",
                ),
            ] {
                headers.insert(name, axum::http::HeaderValue::from_static(value));
            }
            res
        })
        .await
}

pub async fn origin(
    State(site_origin): State<String>,
    req: Request,
    next: Next,
) -> Result<Response> {
    if !req.method().is_safe()
        && req.headers().get("origin").and_then(|v| v.to_str().ok()) != Some(&site_origin)
    {
        return Err(ErrorCode::Forbidden);
    }
    Ok(next.run(req).await)
}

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

impl From<StorageError> for ErrorCode {
    fn from(err: StorageError) -> Self {
        match err {
            StorageError::Invalid => Self::InvalidInput,
            StorageError::Authentication => Self::Unauthenticated,
            StorageError::Forbidden => Self::Forbidden,
            StorageError::Missing => Self::NotFound,
            StorageError::Conflict => Self::Conflict,
            StorageError::Stale => Self::RevisionMismatch,
            StorageError::Denied => Self::Unsatisfied,
            StorageError::Rate => Self::RateLimited,
            StorageError::CommitUnknown | StorageError::Unavailable => Self::Unavailable,
        }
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
        let request_id = REQUEST_ID.try_with(Clone::clone).unwrap_or_default();
        let message = status
            .canonical_reason()
            .unwrap_or("Request failed")
            .to_owned();
        let mut response = (
            status,
            [("x-request-id", request_id.clone())],
            Json(ErrorEnvelope {
                error: ApiError {
                    code: self,
                    message,
                    request_id,
                    field_errors: None,
                    retry_after_ms: retry_after.map(|n| n.saturating_mul(1000)),
                },
            }),
        )
            .into_response();
        if let Some(seconds) = retry_after {
            response.headers_mut().insert("retry-after", seconds.into());
        }
        response
    }
}

pub fn random_value() -> String {
    hex::encode(OsRng.r#gen::<[u8; 32]>())
}
pub fn digest(data: impl AsRef<[u8]>) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>> {
    let mut found = None;
    for line in headers.get_all("cookie") {
        let line = line.to_str().map_err(|_| ErrorCode::Unauthenticated)?;
        for field in line.split(';') {
            let (key, value) = field.split_once('=').unwrap_or((field, ""));
            if key.trim() == name {
                if found.is_some() || value.trim().is_empty() {
                    return Err(ErrorCode::Unauthenticated);
                }
                found = Some(value);
            }
        }
    }
    Ok(found)
}

pub fn session_digest(headers: &HeaderMap) -> Result<Vec<u8>> {
    cookie(headers, "session")?
        .map(digest)
        .ok_or(ErrorCode::Unauthenticated)
}
pub struct User(pub Actor);
pub struct Admin(pub Actor);

impl FromRequestParts<Services> for User {
    type Rejection = ErrorCode;
    async fn from_request_parts(parts: &mut Parts, app: &Services) -> Result<Self> {
        let user_access = <UserAccess as axum::extract::FromRef<_>>::from_ref(app);
        let actor = user_access
            .identity
            .load(&session_digest(&parts.headers)?)
            .await?;
        if !actor.admin
            && user_access
                .integrations
                .as_ref()
                .is_some_and(|c| c.publication.admin_only)
        {
            return Err(ErrorCode::Forbidden);
        }
        if !actor.admin
            || !user_access
                .integrations
                .as_ref()
                .is_some_and(|cfg| cfg.exempt_admin_control)
        {
            let heavy = parts.extensions.get::<super::boundary::Heavy>().is_some();
            let (category, limit) = if heavy { ("heavy", 60) } else { ("user", 1200) };
            user_access
                .waiting
                .throttle_subject(category, actor.id, limit)
                .await?;
        }
        Ok(Self(actor))
    }
}
impl FromRequestParts<Services> for Admin {
    type Rejection = ErrorCode;
    async fn from_request_parts(parts: &mut Parts, app: &Services) -> Result<Self> {
        let User(user) = User::from_request_parts(parts, app).await?;
        if !user.admin {
            return Err(ErrorCode::Forbidden);
        }
        Ok(Self(user))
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

/// The panel and MCP share input validation and the resulting write, including its fingerprint.
pub(crate) struct WriteRequest<'a> {
    pub actor: &'a Actor,
    headers: &'a HeaderMap,
    delegation: Option<storage::pg::mcp::Binding>,
}

impl<'a> WriteRequest<'a> {
    pub fn console(actor: &'a Actor, headers: &'a HeaderMap) -> Self {
        Self {
            actor,
            headers,
            delegation: None,
        }
    }

    pub fn delegated(
        actor: &'a Actor,
        headers: &'a HeaderMap,
        delegation: storage::pg::mcp::Binding,
    ) -> Self {
        Self {
            actor,
            headers,
            delegation: Some(delegation),
        }
    }

    pub fn revision(&self) -> Result<i64> {
        revision(self.headers)
    }

    pub fn operation(self, target: Option<i64>, body: &impl Serialize) -> Result<Operation> {
        let op = operation(self.headers, target, body)?;
        Ok(match self.delegation {
            Some(binding) => op.delegated(binding),
            None => op,
        })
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
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty() && s.len() <= 128)
        .ok_or(ErrorCode::InvalidInput)?
        .to_owned();
    let precondition = headers.get("if-match").map(|h| h.as_bytes());
    let digest = digest(
        serde_json::to_vec(&(target, precondition, body)).map_err(|_| ErrorCode::InvalidInput)?,
    );
    Ok(Operation::new(key, digest))
}
pub fn revision(headers: &HeaderMap) -> Result<i64> {
    let tag = headers
        .get("if-match")
        .ok_or(ErrorCode::PreconditionRequired)?
        .to_str()
        .map_err(|_| ErrorCode::InvalidInput)?;
    id(tag
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or(ErrorCode::InvalidInput)?)
}
pub fn tagged(rev: &str, value: impl Serialize) -> Response {
    ([("etag", format!("\"{rev}\""))], Json(value)).into_response()
}
pub fn id(value: &str) -> Result<i64> {
    value
        .parse::<i64>()
        .ok()
        .filter(|&v| v > 0)
        .ok_or(ErrorCode::InvalidInput)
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
