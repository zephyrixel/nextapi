use crate::Services;
use axum::{extract::State, http::StatusCode};
use std::time::Duration;

pub async fn ready(State(app): State<Services>) -> StatusCode {
    // Acquiring a pooled connection has a deadline. An already connected
    // socket can stall indefinitely, so bound the whole dependency probe.
    let dependencies = async { app.store.ping().await.is_ok() && app.waiting.ping().await.is_ok() };
    if !app.shutdown.is_cancelled()
        && tokio::time::timeout(Duration::from_secs(2), dependencies)
            .await
            .unwrap_or(false)
    {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}
