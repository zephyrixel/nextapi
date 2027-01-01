//! Bind the MCP transport to the console and the PostgreSQL delegation store.
mod tools;

use super::control::factors;
use api::http::mcp::{self, Connection};
use axum::{Router, response::IntoResponse};
use std::sync::Arc;
use storage::{PgPools, RedisWaitRoom};
use tokio_util::sync::CancellationToken;

pub(super) fn routes(
    db: &PgPools,
    origin: String,
    admin_only: bool,
    shutdown: CancellationToken,
    model_routes: crate::routing::ModelRoutes,
    waiting: Arc<RedisWaitRoom>,
) -> Router {
    let dispatch = tools::dispatcher(db, model_routes, waiting.clone());
    let connection = Connection {
        mcp: db.mcp(),
        origin: origin.clone(),
        admin_only,
        version: env!("CARGO_PKG_VERSION"),
        throttle: Arc::new(move |user| {
            let waiting = waiting.clone();
            Box::pin(async move {
                waiting
                    .throttle_subject("mcp", user, 300)
                    .await
                    .map_err(Into::into)
            })
        }),
    };
    mcp::routes(connection, shutdown, dispatch).merge(mcp::oauth::public_routes(origin, db.mcp()))
}

pub(super) fn control(
    db: &PgPools,
    origin: String,
    confirmation: factors::Confirmation,
    verification: factors::Verification,
) -> Router {
    mcp::oauth::control_routes(
        origin,
        db.mcp(),
        Arc::new(move |actor, headers, password| {
            let confirmation = confirmation.clone();
            let verification = verification.clone();
            Box::pin(async move {
                factors::reauthenticate(&confirmation, actor, password)
                    .await
                    .map_err(IntoResponse::into_response)?;
                factors::sensitive(&verification, actor.id, &headers)
                    .await
                    .map_err(IntoResponse::into_response)
            })
        }),
    )
}
