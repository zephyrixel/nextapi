use axum::{
    body::HttpBody,
    extract::{Request, State},
    http::{StatusCode, Version},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{sync::Arc, time::Instant};

use super::error::{Error, REQUEST_ID};

#[derive(Clone, Copy)]
pub struct Heavy;

#[derive(Clone)]
pub struct Context {
    pub rejections: Arc<Rejections>,
    pub record: fn(u64, u16, Instant),
}

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

// Per-process HTTP rejections, separate from supervised calls. No request
// bodies, grant fingerprints, client addresses or model labels are retained.
#[derive(Default)]
pub struct Rejections {
    unauthorized: AtomicU64,
    forbidden: AtomicU64,
    throttled: AtomicU64,
    other: AtomicU64,
}

impl Rejections {
    pub fn snapshot(&self) -> [u64; 4] {
        [
            &self.unauthorized,
            &self.forbidden,
            &self.throttled,
            &self.other,
        ]
        .map(|n| n.load(Relaxed))
    }

    pub(super) fn record(&self, status: StatusCode) {
        let count = match status {
            StatusCode::UNAUTHORIZED => &self.unauthorized,
            StatusCode::FORBIDDEN => &self.forbidden,
            StatusCode::TOO_MANY_REQUESTS => &self.throttled,
            _ => &self.other,
        };
        count.fetch_add(1, Relaxed);
    }
}

pub async fn context(State(context): State<Context>, req: Request, next: Next) -> Response {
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
                    Error::NotFound
                } else {
                    Error::InvalidInput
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
                context.rejections.record(res.status());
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
            (context.record)(id, res.status().as_u16(), started);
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
) -> Result<Response, Error> {
    if !req.method().is_safe()
        && req.headers().get("origin").and_then(|v| v.to_str().ok()) != Some(&site_origin)
    {
        return Err(Error::Forbidden);
    }
    Ok(next.run(req).await)
}
