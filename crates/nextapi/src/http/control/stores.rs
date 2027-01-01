use crate::http::{common::*, dto::ErrorEnvelope};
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
#[utoipa::path(get,path="/api/v2/admin/image-stores",operation_id="listImageStores",
 responses((status=200,body=[ImageStore]),(status="default",body=ErrorEnvelope)))]
pub async fn stores(
    State(stores): State<storage::PgImageStores>,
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
#[utoipa::path(put,path="/api/v2/admin/image-stores",operation_id="setImageStore",params(("Idempotency-Key"=String,Header)),request_body=StoreChange,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set_store(
    State(jobs): State<storage::PgMediaJobs>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<StoreChange>,
) -> Result<StatusCode> {
    let (target, name, hours) = match &body {
        StoreChange::Create {
            name,
            retention_hours,
        } => (None, text(name.clone())?, *retention_hours),
        StoreChange::Delete { id: value } => {
            let store = id(value)?;
            let meta = write_metadata(&headers, Some(store), &body)?;
            jobs.retire_store(&actor, meta, store).await?;
            return Ok(StatusCode::NO_CONTENT);
        }
        StoreChange::Activate { id: value } => (Some(id(value)?), String::new(), 0),
    };
    let meta = write_metadata(&headers, target, &body)?;
    jobs.activate_store(&actor, meta, target, &name, hours)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(post,path="/api/v2/admin/image-stores/check",operation_id="checkImageStore",
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn test_store(
    State(jobs): State<storage::PgMediaJobs>,
    Admin(_): Admin,
) -> Result<StatusCode> {
    jobs.test_store().await?;
    Ok(StatusCode::NO_CONTENT)
}
