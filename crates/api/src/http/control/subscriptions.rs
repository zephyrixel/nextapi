use crate::http::shared::subscriptions::*;
use crate::http::{
    dto::Reference,
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{Admin, User},
    write::{self, WriteRequest, id},
};
use application::subscriptions::{Read, Write};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[utoipa::path(post,path="/api/v2/admin/subscriptions",operation_id="grantSubscription", tag = "subscriptions",
 params(("Idempotency-Key"=String,Header)),request_body=SubscriptionRequest,
 responses((status=201,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn grant_subscription<S: Write>(
    State(subscriptions): State<S>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<SubscriptionRequest>,
) -> Result<(StatusCode, Json<Reference>)> {
    Ok((
        StatusCode::CREATED,
        Json(
            assign_subscription(
                &subscriptions,
                WriteRequest::console(&actor, &headers),
                body,
            )
            .await?,
        ),
    ))
}

#[utoipa::path(get,path="/api/v2/subscriptions",operation_id="listSubscriptions", tag = "subscriptions",
 params(("cursor"=Option<String>,Query)), responses((status=200,body=Page<Subscription>),(status="default",body=ErrorEnvelope)))]
pub async fn list<S: Read>(
    State(entitlements): State<S>,
    User(actor): User,
    Query(q): Query<Cursor>,
) -> Result<Json<Page<Subscription>>> {
    Ok(Json(
        read(&entitlements, Some(actor.id.try_into()?), None, q.cursor).await?,
    ))
}

#[utoipa::path(get,path="/api/v2/admin/subscriptions",operation_id="adminSubscriptions", tag = "subscriptions",
 params(Filters), responses((status=200,body=Page<Subscription>),(status="default",body=ErrorEnvelope)))]
pub async fn admin<S: Read>(
    State(entitlements): State<S>,
    Admin(_): Admin,
    Query(q): Query<Filters>,
) -> Result<Json<Page<Subscription>>> {
    Ok(Json(admin_page(&entitlements, q).await?))
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusChange {
    revision: String,
    revoked: bool,
}

#[utoipa::path(put,path="/api/v2/admin/subscriptions/{id}",operation_id="setSubscription", tag = "subscriptions",
 params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=StatusChange,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set<S: Write>(
    State(subscriptions): State<S>,
    Admin(actor): Admin,
    Path(plan): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<StatusChange>,
) -> Result<StatusCode> {
    let cmd = write::authenticated(&actor, &headers, Some(plan), &body)?;
    subscriptions
        .set_subscription(cmd, plan, id(&body.revision)?, body.revoked)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes<R: Read, W: Write>(read: R, write: W) -> Router {
    Router::new()
        .route(
            "/subscriptions",
            routing::get(list::<R>).with_state(read.clone()),
        )
        .route(
            "/admin/subscriptions",
            routing::get(admin::<R>)
                .with_state(read)
                .merge(routing::post(grant_subscription::<W>).with_state(write.clone())),
        )
        .route(
            "/admin/subscriptions/{id}",
            routing::put(set::<W>).with_state(write),
        )
}
