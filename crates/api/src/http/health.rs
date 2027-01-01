use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

use super::{boundary::Rejections, error::ErrorEnvelope, session::Admin};

type Probe = dyn Fn() -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync;

#[derive(Clone)]
pub struct Readiness {
    probe: Arc<Probe>,
    shutdown: CancellationToken,
}

impl Readiness {
    pub fn new<F: Future<Output = bool> + Send + 'static>(
        shutdown: CancellationToken,
        probe: impl Fn() -> F + Send + Sync + 'static,
    ) -> Self {
        Self {
            shutdown,
            probe: Arc::new(move || Box::pin(probe())),
        }
    }

    async fn check(&self) -> StatusCode {
        // A connected socket can still stall, so bound the entire probe.
        if !self.shutdown.is_cancelled()
            && tokio::time::timeout(Duration::from_secs(2), (self.probe)())
                .await
                .unwrap_or(false)
        {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        }
    }
}

pub(super) fn routes(readiness: Readiness) -> Router {
    Router::new()
        .route("/health/ready", get(ready).with_state(readiness))
        .route("/health/live", get(|| async { "ok" }))
}

async fn ready(State(readiness): State<Readiness>) -> StatusCode {
    readiness.check().await
}

pub fn ingress_route(readiness: Readiness, rejections: Arc<Rejections>) -> Router {
    Router::new().route(
        "/admin/ingress",
        get(ingress).with_state((readiness, rejections)),
    )
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct Ingress {
    unauthorized: u64,
    forbidden: u64,
    throttled: u64,
    other: u64,
    ready: bool,
}

#[utoipa::path(get,path="/api/v2/admin/ingress",operation_id="getIngress",
    responses((status=200,body=Ingress),(status="default",body=ErrorEnvelope)))]
pub async fn ingress(
    State((readiness, rejections)): State<(Readiness, Arc<Rejections>)>,
    Admin(_): Admin,
) -> Json<Ingress> {
    let [unauthorized, forbidden, throttled, other] = rejections.snapshot();
    Json(Ingress {
        unauthorized,
        forbidden,
        throttled,
        other,
        ready: readiness.check().await == StatusCode::OK,
    })
}
