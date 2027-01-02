use crate::http::{
    Operation,
    dto::{Reference, Tender},
    error::{Error, ErrorEnvelope},
    session::User,
    write::{authenticated, id, text},
};
use application::{checkout::RefundRequests, write::AuthenticatedWrite};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use commerce::RefundApplication;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Approve = Operation<(AuthenticatedWrite, commerce::Approval), core_types::RefundId>;
type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct RefundRequest {
    pub amount: Tender,
    pub reason: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct RefundApproval {
    pub request_id: String,
    pub order_id: String,
    pub reason: String,
}

#[utoipa::path(
    post, path = "/api/v2/orders/{id}/refund-requests", operation_id = "requestRefund", tag = "commerce",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header)),
    request_body = RefundRequest,
    responses(
        (status = 201, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn request_refund<S: RefundRequests>(
    State(refunds): State<S>,
    User(actor): User,
    Path(order): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<RefundRequest>,
) -> Result<(StatusCode, Json<Reference>)> {
    if !RefundApplication::accepts(&body.amount.currency, body.amount.scale) {
        return Err(Error::InvalidInput);
    }
    let write = authenticated(&actor, &headers, None, &(order, &body))?;
    let row = refunds
        .request(
            write,
            RefundApplication {
                order: order.try_into()?,
                minor: id(&body.amount.minor_units)?,
                reason: text(body.reason)?,
            },
        )
        .await?
        .get();
    Ok((
        StatusCode::CREATED,
        Json(Reference {
            id: row.to_string(),
            revision: "1".into(),
        }),
    ))
}

#[utoipa::path(
    post, path = "/api/v2/admin/refunds", operation_id = "approveRefund", tag = "commerce",
    params(("Idempotency-Key" = String, Header)),
    request_body = RefundApproval,
    responses(
        (status = 202, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn approve_refund(
    State(approve): State<Approve>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<RefundApproval>,
) -> Result<(StatusCode, Json<Reference>)> {
    actor
        .require("approve_refund")
        .map_err(|_| Error::Forbidden)?;
    let write = authenticated(&actor, &headers, None, &body)?;
    let approval = commerce::Approval {
        order: id(&body.order_id)?.try_into()?,
        request: id(&body.request_id)?.try_into()?,
        reason: text(body.reason)?,
    };
    let row = approve((write, approval)).await?.get();
    Ok((
        StatusCode::ACCEPTED,
        Json(Reference {
            id: row.to_string(),
            revision: "1".into(),
        }),
    ))
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct PendingRefund {
    id: String,
    amount: Tender,
    reason: String,
}

#[utoipa::path(get,path="/api/v2/admin/orders/{id}/refunds",operation_id="pendingRefunds", tag = "commerce",
params(("id"=String,Path)),responses((status=200,body=Vec<PendingRefund>),(status="default",body=ErrorEnvelope)))]
pub async fn pending_refunds<S: RefundRequests>(
    State(refunds): State<S>,
    User(actor): User,
    Path(order): Path<i64>,
) -> Result<Json<Vec<PendingRefund>>> {
    actor.require("read_orders").map_err(|_| Error::Forbidden)?;
    actor
        .require("approve_refund")
        .map_err(|_| Error::Forbidden)?;
    Ok(Json(
        refunds
            .pending_refunds(&actor, order)
            .await?
            .into_iter()
            .map(|row| PendingRefund {
                id: row.id.to_string(),
                amount: Tender {
                    minor_units: row.minor.to_string(),
                    currency: RefundApplication::CURRENCY.into(),
                    scale: RefundApplication::SCALE,
                },
                reason: row.reason,
            })
            .collect(),
    ))
}

pub fn routes<R: RefundRequests>(requests: R, approvals: Approve) -> Router {
    Router::new()
        .route(
            "/orders/{id}/refund-requests",
            post(request_refund::<R>).with_state(requests.clone()),
        )
        .route(
            "/admin/orders/{id}/refunds",
            get(pending_refunds::<R>).with_state(requests),
        )
        .route("/admin/refunds", post(approve_refund).with_state(approvals))
}
