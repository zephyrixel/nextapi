use crate::http::{
    error::{Error, ErrorEnvelope},
    session::Admin,
    write::{id, metadata, text},
};
use application::{
    image_stores::{Change, Profiles, Selection},
    write::Failure,
};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use std::future::Future;

type Result<T> = std::result::Result<T, Error>;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct ImageStore {
    id: String,
    name: String,
    retention_hours: i32,
    active: bool,
    objects: i64,
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum StoreChange {
    Create { name: String, retention_hours: i32 },
    Activate { id: String },
    Delete { id: String },
}
#[utoipa::path(get,path="/api/v2/admin/image-stores",tag="stores",operation_id="listImageStores",
 responses((status=200,body=[ImageStore]),(status="default",body=ErrorEnvelope)))]
pub async fn stores<S: Profiles>(
    State(stores): State<S>,
    Admin(_): Admin,
) -> Result<Json<Vec<ImageStore>>> {
    Ok(Json(
        stores
            .list()
            .await?
            .into_iter()
            .map(|s| ImageStore {
                id: s.id.to_string(),
                name: s.name,
                retention_hours: s.retention_hours,
                active: s.active,
                objects: s.objects,
            })
            .collect(),
    ))
}
#[utoipa::path(put,path="/api/v2/admin/image-stores",tag="stores",operation_id="setImageStore",params(("Idempotency-Key"=String,Header)),request_body=StoreChange,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set_store<S: Change>(
    State(jobs): State<S>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<StoreChange>,
) -> Result<StatusCode> {
    let selection = match &body {
        StoreChange::Create {
            name,
            retention_hours,
        } => Selection::Create {
            name: text(name.clone())?,
            retention_hours: *retention_hours,
        },
        StoreChange::Delete { id: value } => {
            let target = id(value)?;
            jobs.retire_store(&actor, metadata(&headers, Some(target), &body)?, target)
                .await?;
            return Ok(StatusCode::NO_CONTENT);
        }
        StoreChange::Activate { id: value } => Selection::Activate(id(value)?),
    };
    jobs.activate_store(
        &actor,
        metadata(&headers, selection.target(), &body)?,
        selection,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(post,path="/api/v2/admin/image-stores/check",tag="stores",operation_id="checkImageStore",
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn test_store<P, F>(State(probe): State<P>, Admin(_): Admin) -> Result<StatusCode>
where
    P: Fn() -> F + Clone + Send + Sync + 'static,
    F: Future<Output = std::result::Result<(), Failure>> + Send,
{
    probe().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes<S, C, P, F>(stores: S, changes: C, probe: P) -> Router
where
    S: Profiles,
    C: Change,
    P: Fn() -> F + Clone + Send + Sync + 'static,
    F: Future<Output = std::result::Result<(), Failure>> + Send + 'static,
{
    Router::new()
        .route(
            "/admin/image-stores",
            get(self::stores::<S>)
                .with_state(stores)
                .merge(put(set_store::<C>).with_state(changes)),
        )
        .route(
            "/admin/image-stores/check",
            post(test_store::<P, F>).with_state(probe),
        )
}
