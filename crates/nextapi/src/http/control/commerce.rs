use super::ListQuery;
use crate::http::dto::*;

#[utoipa::path(
    post, path = "/api/v2/orders", operation_id = "createOrder",
    params(("Idempotency-Key" = String, Header)),
    request_body = OrderCreate,
    responses(
        (status = 201, body = OrderView),
        (status = 202, body = OrderView),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_order(
    _operation_id: String,
    _body: OrderCreate,
) -> Result<OrderView, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/orders/{id}", operation_id = "getOrder",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = OrderView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_order(_id: String) -> Result<OrderView, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/admin/adjustments", operation_id = "adjustBalance",
    params(("Idempotency-Key" = String, Header)),
    request_body = Adjustment,
    responses(
        (status = 201, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn adjust_balance(
    _operation_id: String,
    _body: Adjustment,
) -> Result<Reference, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/orders/{id}/refund-requests", operation_id = "requestRefund",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header)),
    request_body = RefundRequest,
    responses(
        (status = 201, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn request_refund(
    _id: String,
    _operation_id: String,
    _body: RefundRequest,
) -> Result<Reference, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/admin/refunds", operation_id = "approveRefund",
    params(("Idempotency-Key" = String, Header)),
    request_body = RefundApproval,
    responses(
        (status = 202, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn approve_refund(
    _operation_id: String,
    _body: RefundApproval,
) -> Result<Reference, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/admin/orders/{id}/fulfill", operation_id = "retryFulfillment",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header)),
    responses(
        (status = 202, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn retry_fulfillment(
    _id: String,
    _operation_id: String,
) -> Result<Reference, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/admin/orders", operation_id = "listAdminOrders",
    params(ListQuery),
    responses(
        (status = 200, body = Page<OrderView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_admin_orders(_query: ListQuery) -> Result<Page<OrderView>, ErrorEnvelope> {
    todo!()
}
