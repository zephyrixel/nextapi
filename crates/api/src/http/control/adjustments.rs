use crate::http::{
    dto::{Money, Reference, usd_amount},
    error::{Error, ErrorEnvelope},
    session::Admin,
    write::{WriteRequest, id, text},
};
use application::write::Adjustments;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Adjustment {
    pub owner_id: String,
    pub original_id: Option<String>,
    pub change: Money,
    pub reason: String,
}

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

pub async fn adjust(
    adjustments: &impl Adjustments,
    write: WriteRequest<'_>,
    body: Adjustment,
) -> Result<Reference> {
    let actor = write.actor;
    let op = write.metadata(None, &body)?;
    let adjustment = ledger::Adjustment {
        actor: actor.id.try_into()?,
        authority_revision: actor.revision,
        owner: id(&body.owner_id)?.try_into()?,
        original: match body.original_id {
            Some(value) => Some(id(&value)?.try_into()?),
            None => None,
        },
        change: usd_amount(body.change)?,
        reason: text(body.reason)?,
    };
    let result = adjustments.adjust(op, adjustment).await?;
    Ok(Reference {
        id: result.get().to_string(),
        revision: "1".into(),
    })
}

pub fn routes<S: Adjustments>(adjustments: S) -> Router {
    Router::new().route(
        "/admin/adjustments",
        post(adjust_balance::<S>).with_state(adjustments),
    )
}
