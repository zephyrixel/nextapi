use axum::{extract::State, http::StatusCode};
use std::time::Duration;

#[derive(Clone)]
pub(crate) struct Readiness {
    pub(crate) health: storage::PgHealth,
    pub(crate) waiting: std::sync::Arc<storage::RedisWaitRoom>,
    pub(crate) shutdown: tokio_util::sync::CancellationToken,
}
pub async fn ready(State(app): State<Readiness>) -> StatusCode {
    app.check().await
}

impl Readiness {
    async fn check(&self) -> StatusCode {
        // Acquiring a pooled connection has a deadline. An already connected
        // socket can stall indefinitely, so bound the whole dependency probe.
        let dependencies =
            async { self.health.ping().await.is_ok() && self.waiting.ping().await.is_ok() };
        if !self.shutdown.is_cancelled()
            && tokio::time::timeout(Duration::from_secs(2), dependencies)
                .await
                .unwrap_or(false)
        {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        }
    }
}
use super::{common::Admin, dto::ErrorEnvelope};
use axum::Json;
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
    State((readiness, rejections)): State<(Readiness, std::sync::Arc<crate::http::Rejections>)>,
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
