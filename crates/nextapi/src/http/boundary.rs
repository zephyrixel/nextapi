use super::{common::*, dto::ErrorCode};
use axum::{
    extract::{ConnectInfo, Request},
    middleware::Next,
};
use std::net::{IpAddr, SocketAddr};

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
    State(app): State<Services>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Result<Response> {
    let path = request.uri().path();
    let headers = request.headers();
    if app.shutdown.is_cancelled() {
        return Err(ErrorCode::Unavailable);
    }
    if headers.contains_key("content-encoding") {
        return Ok(StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response());
    }
    let mut origins = headers.get_all("origin").iter();
    if let Some(origin) = origins.next()
        && (origins.next().is_some() || origin.as_bytes() != app.origin.as_bytes())
        && !path.starts_with("/payments/")
    {
        return Err(ErrorCode::Forbidden);
    }
    let inference = path.starts_with("/v1/")
        || path.starts_with("/ws/")
        || path.starts_with("/backend-api/codex/")
        || path.starts_with("/models/")
        || matches!(path, "/models" | "/chat/completions" | "/responses");
    if inference && headers.contains_key("anthropic-beta") {
        return Err(ErrorCode::Unsatisfied);
    }
    let (category, limit) = if path == "/api/v2/sessions"
        || path.starts_with("/api/v2/sessions/")
        || path.starts_with("/api/v2/oauth/")
    {
        ("login", 60)
    } else if path.starts_with("/api/v2/public/") {
        ("public", 600)
    } else if path.starts_with("/api/v2/admin/accounts/")
        && (path.ends_with("/refresh") || path.ends_with("/health"))
    {
        ("probe", 120)
    } else if path.starts_with("/api/v2/") {
        ("control", 2400)
    } else if matches!(
        path,
        "/v1/messages/count_tokens" | "/v1/responses/input_tokens"
    ) {
        ("count", 120)
    } else if inference {
        ("inference", 6000)
    } else {
        return Ok(next.run(request).await);
    };
    let proxy = app.integrations().and_then(|config| config.trusted_proxy);
    let ip = source(peer.ip(), proxy, headers)?;
    app.waiting.throttle(ip, category, limit).await?;
    let response = next.run(request).await;
    if response.status() == StatusCode::UNAUTHORIZED {
        app.waiting.reject_identity(ip).await?;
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
