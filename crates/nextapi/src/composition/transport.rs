use api::http::{boundary::Boundary, health::Readiness};
use std::sync::Arc;
use storage::{PgPools, RedisWaitRoom};
use tokio_util::sync::CancellationToken;

pub(super) fn bind_boundary(
    db: &PgPools,
    waiting: Arc<RedisWaitRoom>,
    provider_policy: bool,
    protocol: Option<api::http::boundary::ProtocolPolicy>,
    trusted_proxy: Option<std::net::IpAddr>,
    origin: &str,
    shutdown: CancellationToken,
) -> (Boundary, Readiness) {
    let inflating = api::http::boundary::InflationLimit(Arc::new(tokio::sync::Semaphore::new(32)));
    let boundary = api::http::boundary::Boundary {
        inflating,
        provider_policy,
        protocol,
        trusted_proxy,
        origin: origin.into(),
        shutdown: shutdown.clone(),
        throttle: api::http::bind(
            waiting.clone(),
            |waiting, (ip, category, limit)| async move { waiting.throttle(ip, category, limit).await },
        ),
        reject_identity: api::http::bind(waiting.clone(), |waiting, ip| async move {
            waiting.reject_identity(ip).await
        }),
    };
    let readiness = api::http::health::Readiness::new(shutdown.clone(), {
        let health = db.health();
        let waiting = waiting.clone();
        move || {
            let health = health.clone();
            let waiting = waiting.clone();
            async move { health.ping().await.is_ok() && waiting.ping().await.is_ok() }
        }
    });
    (boundary, readiness)
}
