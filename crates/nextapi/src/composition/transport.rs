use crate::integrations::Integrations;
use api::http::{boundary::Boundary, health::Readiness};
use std::sync::Arc;
use storage::{PgPools, RedisWaitRoom};
use tokio_util::sync::CancellationToken;

pub(super) fn bind_boundary(
    db: &PgPools,
    waiting: Arc<RedisWaitRoom>,
    integrations: Option<&Integrations>,
    origin: &str,
    shutdown: CancellationToken,
) -> (Boundary, Readiness) {
    let inflating = api::http::boundary::InflationLimit(Arc::new(tokio::sync::Semaphore::new(32)));
    let boundary = api::http::boundary::Boundary {
        inflating: inflating.clone(),
        provider_policy: integrations.is_some(),
        protocol: integrations
            .as_ref()
            .and_then(|config| config.protocol.clone()),
        trusted_proxy: integrations
            .as_ref()
            .and_then(|config| config.trusted_proxy),
        origin: origin.into(),
        shutdown: shutdown.clone(),
        throttle: Arc::new({
            let waiting = waiting.clone();
            move |ip, category, limit| {
                let waiting = waiting.clone();
                Box::pin(async move {
                    waiting
                        .throttle(ip, category, limit)
                        .await
                        .map_err(Into::into)
                })
            }
        }),
        reject_identity: Arc::new({
            let waiting = waiting.clone();
            move |ip| {
                let waiting = waiting.clone();
                Box::pin(async move { waiting.reject_identity(ip).await.map_err(Into::into) })
            }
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
