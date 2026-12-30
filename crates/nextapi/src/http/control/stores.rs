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
pub async fn stores(State(app): State<Services>, Admin(_): Admin) -> Result<Json<Vec<ImageStore>>> {
    Ok(Json(
        app.store
            .image_stores()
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
    State(app): State<Services>,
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
            let cmd = command(actor.id, &headers, "retire_store", Some(id(value)?), &body)?;
            app.store.retire_store(cmd, actor.revision).await?;
            return Ok(StatusCode::NO_CONTENT);
        }
        StoreChange::Activate { id: value } => (Some(id(value)?), String::new(), 0),
    };
    let cmd = command(actor.id, &headers, "image_store", target, &body)?;
    app.store
        .activate_store(cmd, actor.revision, &name, hours)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(post,path="/api/v2/admin/image-stores/check",operation_id="checkImageStore",
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn test_store(State(app): State<Services>, Admin(_): Admin) -> Result<StatusCode> {
    app.store.test_store().await?;
    Ok(StatusCode::NO_CONTENT)
}
