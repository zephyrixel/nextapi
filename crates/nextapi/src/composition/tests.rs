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
    let admin = sqlx::PgPool::connect(&format!(
        "postgresql://postgres@127.0.0.1:{postgres}/postgres"
    ))
    .await?;
    sqlx::query("CREATE DATABASE assembled_router TEMPLATE template0")
        .execute(&admin)
        .await?;
    let db = PgPools::connect(&format!(
        "postgresql://postgres@127.0.0.1:{postgres}/assembled_router"
    ))
    .await?;
    let installation = db.installation();
    installation.migrate().await?;
    installation
        .initialize(&[("synthetic-operator".into(), "synthetic-disabled".into())])
        .await?;
    let waiting = RedisWaitRoom::connect(&format!("redis://127.0.0.1:{redis}")).await?;
    let deployment = Deployment::Fixtures(None);
    let origin = "http://127.0.0.1:8080";
    let (router, mut server) =
        application(&db, waiting, deployment, "127.0.0.1:8080".parse()?).await?;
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
    // A completed resident loop is a deployment failure. Its peers must drain
    // before serve returns, even with active recovery and a model listener.
    let shutdown = server.shutdown.clone();
    let tasks = server.tasks.clone();
    server
        .workers
        .push(Worker::new("synthetic early exit", async {}));
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        server.serve(listener, router),
    )
    .await?;
    assert_eq!(result, Err(cli::SERVER_FAILED));
    assert!(shutdown.is_cancelled());
    assert!(tasks.is_closed() && tasks.is_empty());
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
