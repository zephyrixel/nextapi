use super::Operation;
use axum::{
    body::{Body, HttpBody, to_bytes},
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, Method, StatusCode, Version},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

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

pub(crate) const BODY_LIMIT: usize = 256 * 1024;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolPolicy {
    pub minimum: semver::Version,
    pub maximum: semver::Version,
    pub recommended: semver::Version,
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub required: bool,
}

impl ProtocolPolicy {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.minimum.cmp_precedence(&self.recommended).is_gt()
            || self.recommended.cmp_precedence(&self.maximum).is_gt()
            || self.capabilities.iter().any(|v| {
                !matches!(
                    v.as_str(),
                    "json" | "sse" | "ws" | "tools" | "history" | "images" | "embeddings"
                )
            })
        {
            return Err("invalid protocol policy");
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct InflationLimit(pub Arc<Semaphore>);

#[derive(Clone)]
pub struct Boundary {
    pub inflating: InflationLimit,
    pub provider_policy: bool,
    pub protocol: Option<ProtocolPolicy>,
    pub trusted_proxy: Option<IpAddr>,
    pub origin: String,
    pub shutdown: CancellationToken,
    pub throttle: Operation<(IpAddr, &'static str, i64), ()>,
    pub reject_identity: Operation<IpAddr, ()>,
}

fn inflate(bytes: &[u8]) -> Result<Body, StatusCode> {
    let mut output = Vec::new();
    flate2::read::MultiGzDecoder::new(bytes)
        .take(BODY_LIMIT as u64 + 1)
        .read_to_end(&mut output)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    if output.len() > BODY_LIMIT {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    Ok(Body::from(output))
}

fn source(peer: IpAddr, trusted: Option<IpAddr>, headers: &HeaderMap) -> Result<IpAddr, Error> {
    if trusted != Some(peer) {
        return Ok(peer);
    }
    let mut values = headers.get_all("x-real-ip").iter();
    let address = values
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<IpAddr>().ok())
        .ok_or(Error::Forbidden)?;
    if values.next().is_some() {
        return Err(Error::Forbidden);
    }
    Ok(address.to_canonical())
}

pub async fn enforce(
    State(boundary): State<Boundary>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut request: Request,
    next: Next,
) -> Result<Response, Error> {
    let path = request.uri().path();
    let headers = request.headers();
    if boundary.shutdown.is_cancelled() {
        return Err(Error::Unavailable);
    }
    let mut origins = headers.get_all("origin").iter();
    if let Some(origin) = origins.next()
        && (origins.next().is_some() || origin.as_bytes() != boundary.origin.as_bytes())
        && !path.starts_with("/payments/")
    {
        return Err(Error::Forbidden);
    }
    // Only the unversioned discovery alias shares its path with a console page.
    // Resolve navigation before inference policy and credential extraction.
    if path == "/models"
        && let Some(page) = super::assets::navigation(&request)
    {
        return Ok(page);
    }
    let inference = path.starts_with("/v1/")
        || path.starts_with("/v1beta/")
        || path.starts_with("/antigravity/")
        || super::media::is_path(path)
        || path.starts_with("/ws/")
        || path.starts_with("/backend-api/codex/")
        || path.starts_with("/models/")
        || matches!(
            path,
            "/models"
                | "/web_search"
                | "/x_search"
                | "/alpha/search"
                | "/chat/completions"
                | "/responses"
                | "/responses/compact"
        );
    let intent = if inference {
        let socket = request.method() == Method::GET
            && (path.ends_with("/responses") || path.starts_with("/ws/"));
        let intent = super::inference::read_intent(headers, path, socket)?;
        gateway::invoke::require_provider_policy(&intent, boundary.provider_policy)
            .map_err(application::write::Failure::from)?;
        Some(intent)
    } else {
        None
    };
    let mut recommended = None;
    if inference && let Some(policy) = boundary.protocol.as_ref() {
        if headers.get_all("x-client-version").iter().count() > 1 {
            return Err(Error::InvalidInput);
        }
        if let Some(v) = headers.get("x-client-version") {
            let version = v
                .to_str()
                .ok()
                .and_then(|v| v.parse::<semver::Version>().ok())
                .ok_or(Error::InvalidInput)?;
            if version.cmp_precedence(&policy.minimum).is_lt()
                || version.cmp_precedence(&policy.maximum).is_gt()
            {
                return Err(Error::Unsatisfied);
            }
            if version.cmp_precedence(&policy.recommended).is_lt() {
                recommended = Some(policy.recommended.to_string());
            }
        } else if policy.required {
            return Err(Error::Unsatisfied);
        }
        for list in headers.get_all("x-client-capabilities") {
            if list
                .to_str()
                .map_err(|_| Error::InvalidInput)?
                .split(',')
                .any(|cap| !policy.capabilities.iter().any(|v| v == cap.trim()))
            {
                return Err(Error::Unsatisfied);
            }
        }
    }
    let compressed = headers.contains_key("content-encoding");
    if compressed
        && !(inference
            && request.method() == Method::POST
            && headers.get_all("content-encoding").iter().count() == 1
            && headers
                .get("content-encoding")
                .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"gzip")))
    {
        return Ok(StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response());
    }
    let heavy = (path.starts_with("/api/v2/admin/accounts/")
        && (path.ends_with("/refresh") || path.ends_with("/health")))
        || path.ends_with("/rebuild")
        || path.ends_with("/confirm")
        || path.ends_with("/archive");
    let (category, limit) = if path == "/api/v2/mcp/oauth/register" {
        ("mcp_register", 10)
    } else if path.starts_with("/api/v2/mcp/oauth/") {
        ("mcp_oauth", 60)
    } else if path == "/api/v2/mcp" {
        ("mcp_transport", 600)
    } else if path == "/api/v2/sessions"
        || path.starts_with("/api/v2/sessions/")
        || path.starts_with("/api/v2/oauth/")
        || path.starts_with("/api/v2/auth/callback/")
        || path.starts_with("/api/v2/email/")
        || path.starts_with("/api/v2/passkeys/")
        || path.starts_with("/api/v2/me/passkeys")
        || path.starts_with("/api/v2/wechat/")
        || path.ends_with("/wechat")
    {
        ("login", 60)
    } else if path.starts_with("/api/v2/public/") {
        ("public", 600)
    } else if heavy {
        ("probe", 120)
    } else if path.starts_with("/api/v2/") {
        ("control", 2400)
    } else if matches!(
        path,
        "/v1/messages/count_tokens"
            | "/antigravity/v1/messages/count_tokens"
            | "/v1/responses/input_tokens"
    ) || ((path.starts_with("/v1beta/models/")
        || path.starts_with("/antigravity/v1beta/models/"))
        && path.ends_with(":countTokens"))
    {
        ("count", 120)
    } else if inference {
        ("inference", 6000)
    } else {
        return Ok(next.run(request).await);
    };
    let ip = source(peer.ip().to_canonical(), boundary.trusted_proxy, headers)?;
    (boundary.throttle)((ip, category, limit)).await?;
    request.extensions_mut().insert(ip);
    if let Some(intent) = intent {
        request.extensions_mut().insert(intent);
    }
    if heavy {
        request.extensions_mut().insert(Heavy);
    }
    if compressed {
        let _slot = boundary
            .inflating
            .0
            .try_acquire()
            .map_err(|_| Error::Capacity)?;
        let (mut parts, body) = request.into_parts();
        let bytes =
            match tokio::time::timeout(Duration::from_secs(10), to_bytes(body, BODY_LIMIT)).await {
                Err(_) => return Err(Error::Timeout),
                Ok(Err(_)) => return Ok(StatusCode::PAYLOAD_TOO_LARGE.into_response()),
                Ok(Ok(bytes)) => bytes,
            };
        let body = match inflate(&bytes) {
            Ok(body) => body,
            Err(status) => return Ok(status.into_response()),
        };
        parts.headers.remove("content-encoding");
        parts.headers.remove("content-length");
        request = Request::from_parts(parts, body);
    }
    let mut response = next.run(request).await;
    if let Some(v) = recommended {
        response.headers_mut().insert(
            "x-recommended-version",
            v.parse().map_err(|_| Error::Unavailable)?,
        );
    }
    if response.status() == StatusCode::UNAUTHORIZED {
        (boundary.reject_identity)(ip).await?;
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_configured_peer_can_supply_one_source_address() {
        let peer = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        let mut headers = HeaderMap::new();
        assert!(source(peer, Some(peer), &headers).is_err());
        headers.insert("x-real-ip", "192.0.2.10".parse().unwrap());
        assert_eq!(source(peer, None, &headers).ok(), Some(peer));
        assert_eq!(
            source(peer, Some(peer), &headers).ok(),
            "192.0.2.10".parse().ok()
        );
        headers.append("x-real-ip", "192.0.2.11".parse().unwrap());
        assert!(source(peer, Some(peer), &headers).is_err());
    }
}
