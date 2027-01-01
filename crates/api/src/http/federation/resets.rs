use crate::http::{
    error::{Error, ErrorEnvelope},
    session::Admin,
    write,
};
use application::resets::Credits;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::get as route_get,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, ToSchema)]
pub struct ResetOffer {
    remaining: u32,
    ticket: Option<String>,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResetConfirmation {
    ticket: String,
    confirm: bool,
}

#[derive(Serialize, ToSchema)]
pub struct ResetResult {
    outcome: String,
}

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}/reset-credit",operation_id="getResetCredit",tag="super::federation::resets",
params(("id"=String,Path)),responses((status=200,body=ResetOffer),(status="default",body=ErrorEnvelope)))]
pub async fn get<S: Credits>(
    State(offers): State<S>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<ResetOffer>> {
    let offer = offers.credit(id).await?;
    Ok(Json(ResetOffer {
        ticket: offer.ticket,
        remaining: offer.remaining,
    }))
}

#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/reset-credit",operation_id="redeemResetCredit",tag="super::federation::resets",
params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=ResetConfirmation,
responses((status=200,body=ResetResult),(status="default",body=ErrorEnvelope)))]
pub async fn redeem<S: Credits>(
    State(offers): State<S>,
    Admin(actor): Admin,
    Path(account): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<ResetConfirmation>,
) -> Result<Json<ResetResult>> {
    if !body.confirm || body.ticket.len() != 64 {
        return Err(Error::InvalidInput);
    }
    let cmd = write::authenticated(&actor, &headers, None, &(account, &body))?;
    Ok(Json(ResetResult {
        outcome: offers.redeem(cmd, account, body.ticket).await?,
    }))
}

pub fn routes<S: Credits>(offers: S) -> Router {
    Router::new().route(
        "/admin/accounts/{id}/reset-credit",
        route_get(get::<S>).post(redeem::<S>).with_state(offers),
    )
}
