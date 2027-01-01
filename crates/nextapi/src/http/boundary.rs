use super::{common::*, dto::ErrorCode};
use axum::body::{Body, to_bytes};
use axum::{
    extract::{ConnectInfo, Request},
    middleware::Next,
};
use std::{
    io::Read,
    net::{IpAddr, SocketAddr},
    time::Duration,
};

crate::substate! {
    Boundary {
        inflating: crate::composition::InflationLimit,
        integrations: crate::integrations::Configured,
        origin: String,
        shutdown: tokio_util::sync::CancellationToken,
        waiting: std::sync::Arc<storage::RedisWaitRoom>,
    }
}
#[derive(Clone, Copy)]
pub(super) struct Heavy;
pub(super) const BODY_LIMIT: usize = 256 * 1024;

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

fn source(peer: IpAddr, trusted: Option<IpAddr>, headers: &HeaderMap) -> Result<IpAddr> {
    if trusted != Some(peer) {
        return Ok(peer);
    }
    let mut values = headers.get_all("x-real-ip").iter();
    let address = values
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<IpAddr>().ok())
        .ok_or(ErrorCode::Forbidden)?;
    if values.next().is_some() {
        return Err(ErrorCode::Forbidden);
    }
    Ok(address.to_canonical())
}

pub async fn enforce(
    State(boundary): State<Boundary>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut request: Request,
    next: Next,
) -> Result<Response> {
    let path = request.uri().path();
    let headers = request.headers();
    if boundary.shutdown.is_cancelled() {
        return Err(ErrorCode::Unavailable);
    }
    let mut origins = headers.get_all("origin").iter();
    if let Some(origin) = origins.next()
        && (origins.next().is_some() || origin.as_bytes() != boundary.origin.as_bytes())
        && !path.starts_with("/payments/")
    {
        return Err(ErrorCode::Forbidden);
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
        || super::av::is_media_path(path)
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
        let socket = request.method() == axum::http::Method::GET
            && (path.ends_with("/responses") || path.starts_with("/ws/"));
        let intent = providers::adaptation::Intent::read(headers, path, socket)
            .map_err(super::inference::adaptation_error)?;
        if intent.requires_beta() && boundary.integrations.as_ref().is_none() {
            return Err(ErrorCode::Unsatisfied);
        }
        Some(intent)
    } else {
        None
    };
    let mut recommended = None;
    if inference
        && let Some(policy) = boundary
            .integrations
            .as_ref()
            .and_then(|c| c.protocol.as_ref())
    {
        if headers.get_all("x-client-version").iter().count() > 1 {
            return Err(ErrorCode::InvalidInput);
        }
        if let Some(v) = headers.get("x-client-version") {
            let version = v
                .to_str()
                .ok()
                .and_then(|v| v.parse::<semver::Version>().ok())
                .ok_or(ErrorCode::InvalidInput)?;
            if version.cmp_precedence(&policy.minimum).is_lt()
                || version.cmp_precedence(&policy.maximum).is_gt()
            {
                return Err(ErrorCode::Unsatisfied);
            }
            if version.cmp_precedence(&policy.recommended).is_lt() {
                recommended = Some(policy.recommended.to_string());
            }
        } else if policy.required {
            return Err(ErrorCode::Unsatisfied);
        }
        for list in headers.get_all("x-client-capabilities") {
            if list
                .to_str()
                .map_err(|_| ErrorCode::InvalidInput)?
                .split(',')
                .any(|cap| !policy.capabilities.iter().any(|v| v == cap.trim()))
            {
                return Err(ErrorCode::Unsatisfied);
            }
        }
    }
    let compressed = headers.contains_key("content-encoding");
    if compressed
        && !(inference
            && request.method() == axum::http::Method::POST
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
    let proxy = boundary
        .integrations
        .as_ref()
        .and_then(|config| config.trusted_proxy);
    let ip = source(peer.ip().to_canonical(), proxy, headers)?;
    boundary.waiting.throttle(ip, category, limit).await?;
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
            .map_err(|_| ErrorCode::Capacity)?;
        let (mut parts, body) = request.into_parts();
        let bytes =
            match tokio::time::timeout(Duration::from_secs(10), to_bytes(body, BODY_LIMIT)).await {
                Err(_) => return Err(ErrorCode::Timeout),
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
            v.parse().map_err(|_| ErrorCode::Unavailable)?,
        );
    }
    if response.status() == StatusCode::UNAUTHORIZED {
        boundary.waiting.reject_identity(ip).await?;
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
