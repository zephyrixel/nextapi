use super::*;
use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode},
};
use std::net::SocketAddr;
use tower::ServiceExt;

#[tokio::test]
#[ignore = "requires isolated PostgreSQL and Redis"]
async fn assembled_router_preserves_methods_and_boundaries()
-> Result<(), Box<dyn std::error::Error>> {
    let postgres = std::env::var("M0_PG_PORT")?;
    let redis = std::env::var("M0_REDIS_PORT")?;
    let db = PgPools::connect(&format!(
        "postgresql://postgres@127.0.0.1:{postgres}/postgres"
    ))
    .await?;
    let waiting = RedisWaitRoom::connect(&format!("redis://127.0.0.1:{redis}")).await?;
    let deployment = Deployment::Fixtures {
        models: providers::simulated::SimulatedConnector::local("127.0.0.1:0".parse()?)?,
        rail: Arc::new(payments::simulated::Simulated::new(&[1; 32])),
    };
    let origin = "http://127.0.0.1:8080";
    let (router, _) = application(&db, waiting, deployment, origin.into());
    let peer: SocketAddr = "127.0.0.1:40000".parse()?;
    use StatusCode as Status;
    check_contract(&router, peer).await?;
    for (method, path, source, expected) in [
        (
            "GET",
            "/api/v2/api/v2/public/protocol",
            origin,
            Status::NOT_FOUND,
        ),
        (
            "GET",
            "/payments/synthetic/notify",
            "https://other.invalid",
            Status::NOT_FOUND,
        ),
        (
            "POST",
            "/payments/synthetic/1/notify",
            "https://other.invalid",
            Status::NOT_FOUND,
        ),
        ("GET", "/health/ready", origin, Status::OK),
        ("GET", "/api/v2/public/protocol", origin, Status::OK),
        ("GET", "/api/v2/admin/users", origin, Status::UNAUTHORIZED),
        ("POST", "/api/v2/admin/users", origin, Status::UNAUTHORIZED),
        (
            "POST",
            "/api/v2/admin/users",
            "https://other.invalid",
            Status::FORBIDDEN,
        ),
        ("GET", "/v1beta/models/model", origin, Status::UNAUTHORIZED),
        ("POST", "/v1beta/models/model", origin, Status::UNAUTHORIZED),
        (
            "POST",
            "/antigravity/v1beta/models/model",
            origin,
            Status::UNAUTHORIZED,
        ),
        (
            "POST",
            "/backend-api/codex/responses",
            origin,
            Status::UNAUTHORIZED,
        ),
        ("GET", "/v1/files/1", origin, Status::UNAUTHORIZED),
        ("DELETE", "/v1/files/1", origin, Status::UNAUTHORIZED),
    ] {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("origin", source)
            .extension(ConnectInfo(peer))
            .body(Body::empty())?;
        let response = router.clone().oneshot(request).await?;
        assert_eq!(response.status(), expected, "{method} {path}");
        assert!(response.headers().contains_key("x-request-id"));
    }
    Ok(())
}

// Axum reports all registered methods on OPTIONS without executing a handler.
async fn check_contract(
    router: &axum::Router,
    peer: SocketAddr,
) -> Result<(), Box<dyn std::error::Error>> {
    let paths = api::contract::export().paths.paths;
    assert!(!paths.is_empty());
    for (template, path) in paths {
        let uri = template
            .split('/')
            .map(|part| if part.starts_with('{') { "1" } else { part })
            .collect::<Vec<_>>()
            .join("/");
        let request = Request::builder()
            .method("OPTIONS")
            .uri(&uri)
            .extension(ConnectInfo(peer))
            .body(Body::empty())?;
        let response = router.clone().oneshot(request).await?;
        assert_eq!(
            response.status(),
            StatusCode::METHOD_NOT_ALLOWED,
            "{template}"
        );
        let allowed = response.headers()["allow"].to_str()?;
        for (method, operation) in [
            ("GET", path.get),
            ("POST", path.post),
            ("PUT", path.put),
            ("PATCH", path.patch),
            ("DELETE", path.delete),
        ] {
            if operation.is_some() {
                assert!(
                    allowed.split(',').any(|m| m.trim() == method),
                    "missing {method} {template}"
                );
            }
        }
    }
    Ok(())
}
