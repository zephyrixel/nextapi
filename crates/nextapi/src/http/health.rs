use axum::{extract::State, http::StatusCode};
use std::time::Duration;

crate::substate! {
    Readiness {
        health: storage::PgHealth,
        waiting: std::sync::Arc<storage::RedisWaitRoom>,
        shutdown: tokio_util::sync::CancellationToken,
    }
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
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

// Per-process HTTP rejections, separate from supervised calls. No request
// bodies, grant fingerprints, client addresses or model labels are retained.
#[derive(Default)]
pub(crate) struct Rejections {
    unauthorized: AtomicU64,
    forbidden: AtomicU64,
    throttled: AtomicU64,
    other: AtomicU64,
}

impl Rejections {
    pub(crate) fn snapshot(&self) -> [u64; 4] {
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
    State(readiness): State<Readiness>,
    State(rejections): State<std::sync::Arc<crate::http::Rejections>>,
    Admin(_): Admin,
) -> Json<Ingress> {
    let r = &rejections;
    Json(Ingress {
        unauthorized: r.unauthorized.load(Relaxed),
        forbidden: r.forbidden.load(Relaxed),
        throttled: r.throttled.load(Relaxed),
        other: r.other.load(Relaxed),
        ready: readiness.check().await == StatusCode::OK,
    })
}
