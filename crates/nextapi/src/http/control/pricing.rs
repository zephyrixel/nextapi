use crate::http::dto::*;

#[utoipa::path(
    post, path = "/api/v2/admin/prices", operation_id = "createPrice",
    params(("Idempotency-Key" = String, Header)),
    request_body = PriceCreate,
    responses(
        (status = 201, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_price(
    _operation_id: String,
    _body: PriceCreate,
) -> Result<Reference, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/admin/routes/preview", operation_id = "previewRoute",
    request_body = PreviewRequest,
    responses(
        (status = 200, body = Preview),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn preview_route(_body: PreviewRequest) -> Result<Preview, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/admin/prices/preview", operation_id = "previewPrice",
    request_body = PreviewRequest,
    responses(
        (status = 200, body = Preview),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn preview_price(_body: PreviewRequest) -> Result<Preview, ErrorEnvelope> {
    todo!()
}
