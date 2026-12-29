use super::ListQuery;
use crate::http::dto::*;

#[utoipa::path(
    get, path = "/api/v2/usage", operation_id = "listUsage",
    params(ListQuery),
    responses(
        (status = 200, body = Page<CallView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_usage(_query: ListQuery) -> Result<Page<CallView>, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/calls/{id}", operation_id = "getCall",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = CallView),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_call(_id: String) -> Result<CallView, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/subscriptions", operation_id = "listSubscriptions",
    params(ListQuery),
    responses(
        (status = 200, body = Page<Subscription>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_subscriptions(_query: ListQuery) -> Result<Page<Subscription>, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/admin/calls/{id}", operation_id = "diagnoseCall",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = Diagnostic),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn diagnose_call(_id: String) -> Result<Diagnostic, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/admin/reviews", operation_id = "listReviews",
    params(ListQuery),
    responses(
        (status = 200, body = Page<Review>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_reviews(_query: ListQuery) -> Result<Page<Review>, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/admin/reviews/{id}/resolve", operation_id = "resolveReview",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header)),
    request_body = ReviewDecision,
    responses(
        (status = 200, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn resolve_review(
    _id: String,
    _operation_id: String,
    _body: ReviewDecision,
) -> Result<Reference, ErrorEnvelope> {
    todo!()
}
