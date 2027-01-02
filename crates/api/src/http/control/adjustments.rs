use crate::http::shared::adjustments::*;
use crate::http::{
    dto::Reference,
    error::{Error, ErrorEnvelope},
    session::Admin,
    write::WriteRequest,
};
use application::write::Adjustments;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};

type Result<T> = std::result::Result<T, Error>;

#[utoipa::path(
    post, path = "/api/v2/admin/adjustments", operation_id = "adjustBalance", tag = "commerce",
    params(("Idempotency-Key" = String, Header)),
    request_body = Adjustment,
    responses(
        (status = 201, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn adjust_balance<S: Adjustments>(
    State(adjustments): State<S>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<Adjustment>,
) -> Result<(StatusCode, Json<Reference>)> {
    let result = adjust(&adjustments, WriteRequest::console(&actor, &headers), body).await?;
    Ok((StatusCode::CREATED, Json(result)))
}

pub fn routes<S: Adjustments>(adjustments: S) -> Router {
    Router::new().route(
        "/admin/adjustments",
        post(adjust_balance::<S>).with_state(adjustments),
    )
}
