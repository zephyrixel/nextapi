pub mod boundary;
pub mod control;
pub mod dto;
pub mod error;
pub mod federation;
pub mod inference;
pub mod payment;
pub mod profiles;
pub mod session;
pub mod write;

pub mod assets;
#[cfg(feature = "fixtures")]
pub mod fixtures;
pub mod request_log;

pub mod mcp;
pub mod member_write;
pub mod response;

pub mod health;
pub mod media;
pub mod page;

use axum::{Router, extract::DefaultBodyLimit, middleware};
use std::sync::Arc;

/// Mount the bound route groups and apply the shared transport policy once.
pub fn router(
    routes: Router,
    control: Router,
    session: session::Session,
    boundary: boundary::Boundary,
    readiness: health::Readiness,
    rejections: Arc<boundary::Rejections>,
) -> Router {
    let control = control
        .route(
            "/public/protocol",
            axum::routing::get(protocol).with_state(boundary.protocol.clone()),
        )
        .route_layer(axum::Extension(session))
        .route_layer(middleware::from_fn_with_state(
            boundary.origin.clone(),
            boundary::origin,
        ));
    routes
        .nest("/api/v2", control)
        .merge(health::routes(readiness))
        .fallback(assets::serve)
        .layer(DefaultBodyLimit::max(boundary::BODY_LIMIT))
        .layer(middleware::from_fn_with_state(boundary, boundary::enforce))
        .layer(middleware::from_fn_with_state(
            boundary::Context {
                rejections,
                record: request_log::record,
            },
            boundary::context,
        ))
}

async fn protocol(
    axum::extract::State(policy): axum::extract::State<Option<boundary::ProtocolPolicy>>,
) -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({"versions": policy}))
}
