use super::ListQuery;
use crate::http::dto::*;

#[utoipa::path(
    get, path = "/api/v2/public/site", operation_id = "publicSite",
    responses(
        (status = 200, body = Site, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn public_site() -> Result<Site, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/me", operation_id = "currentUser",
    responses(
        (status = 200, body = Me, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn current_user() -> Result<Me, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/sessions", operation_id = "createSession",
    request_body = SessionRequest,
    responses(
        (status = 201, body = SessionResult),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_session(_body: SessionRequest) -> Result<SessionResult, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/sessions/refresh", operation_id = "refreshSession",
    responses(
        (status = 200, body = SessionResult),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn refresh_session() -> Result<SessionResult, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    delete, path = "/api/v2/sessions/current", operation_id = "endSession",
    responses(
        (status = 204),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn end_session() -> Result<(), ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/keys", operation_id = "listKeys",
    params(ListQuery),
    responses(
        (status = 200, body = Page<KeyView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_keys(_query: ListQuery) -> Result<Page<KeyView>, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/keys", operation_id = "createKey",
    params(("Idempotency-Key" = String, Header)),
    request_body = KeyCreate,
    responses(
        (status = 201, body = KeyCreated),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_key(
    _operation_id: String,
    _body: KeyCreate,
) -> Result<KeyCreated, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/keys/{id}", operation_id = "getKey",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = KeyView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_key(_id: String) -> Result<KeyView, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    patch, path = "/api/v2/keys/{id}", operation_id = "updateKey",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header), ("If-Match" = String, Header)),
    request_body = KeyPatch,
    responses(
        (status = 200, body = KeyView),
        (status = 412, body = ErrorEnvelope),
        (status = 428, body = ErrorEnvelope),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn update_key(
    _id: String,
    _operation_id: String,
    _revision: String,
    _body: KeyPatch,
) -> Result<KeyView, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    delete, path = "/api/v2/keys/{id}", operation_id = "revokeKey",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header), ("If-Match" = String, Header)),
    responses(
        (status = 204),
        (status = 412, body = ErrorEnvelope),
        (status = 428, body = ErrorEnvelope),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn revoke_key(
    _id: String,
    _operation_id: String,
    _revision: String,
) -> Result<(), ErrorEnvelope> {
    todo!()
}
