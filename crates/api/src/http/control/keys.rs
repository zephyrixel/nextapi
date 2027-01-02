use crate::http::shared::keys::*;
use crate::http::{
    error::{Error, ErrorEnvelope},
    page::{ListQuery, Page},
    response::tagged,
    session::User,
    write::WriteRequest,
};
use application::keys::Keys;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::get,
};

type Result<T> = std::result::Result<T, Error>;

#[utoipa::path(
    get, path = "/api/v2/keys", tag = "identity", operation_id = "listKeys",
    params(ListQuery),
    responses(
        (status = 200, body = Page<KeyView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_keys<K: Keys>(
    State(identity): State<K>,
    User(actor): User,
) -> Result<Json<Page<KeyView>>> {
    Ok(Json(key_page(&identity, actor.id).await?))
}

#[utoipa::path(
    post, path = "/api/v2/keys", tag = "identity", operation_id = "createKey",
    params(("Idempotency-Key" = String, Header)),
    request_body = KeyCreate,
    responses(
        (status = 201, body = KeyCreated),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_key<K: Keys>(
    State(identity): State<K>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<KeyCreate>,
) -> Result<(StatusCode, Json<KeyCreated>)> {
    Ok((
        StatusCode::CREATED,
        Json(issue_key(&identity, WriteRequest::console(&actor, &headers), body).await?),
    ))
}

#[utoipa::path(
    get, path = "/api/v2/keys/{id}", tag = "identity", operation_id = "getKey",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = KeyView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_key<K: Keys>(
    State(identity): State<K>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Response> {
    let key = read(&identity, actor.id, id).await?;
    Ok(tagged(&key.revision, &key))
}

#[utoipa::path(
    patch, path = "/api/v2/keys/{id}", tag = "identity", operation_id = "updateKey",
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
pub async fn update_key<K: Keys>(
    State(identity): State<K>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<KeyPatch>,
) -> Result<Response> {
    let view = edit_key(&identity, WriteRequest::console(&actor, &headers), id, body).await?;
    Ok(tagged(&view.revision, &view))
}

#[utoipa::path(
    delete, path = "/api/v2/keys/{id}", tag = "identity", operation_id = "revokeKey",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header), ("If-Match" = String, Header)),
    responses(
        (status = 204),
        (status = 412, body = ErrorEnvelope),
        (status = 428, body = ErrorEnvelope),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn revoke_key<K: Keys>(
    State(identity): State<K>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    remove_key(&identity, WriteRequest::console(&actor, &headers), id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes<K: Keys>(keys: K) -> Router {
    Router::new()
        .route(
            "/keys",
            get(list_keys::<K>)
                .post(create_key::<K>)
                .with_state(keys.clone()),
        )
        .route(
            "/keys/{id}",
            get(get_key::<K>)
                .patch(update_key::<K>)
                .delete(revoke_key::<K>)
                .with_state(keys),
        )
}
