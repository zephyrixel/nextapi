use crate::http::{
    Operation,
    error::Error,
    session::Admin,
    write::{authenticated, revision, text, typed_id},
};
use application::write::AuthenticatedWrite;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use core_types::GroupId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
type Result<T> = std::result::Result<T, Error>;
type CopyGroup = Operation<(AuthenticatedWrite, GroupId, i64, String), GroupId>;
type Read = Operation<(), Value>;
type Save = Operation<(AuthenticatedWrite, i64, Option<GroupId>, Option<String>), i64>;

pub fn routes(copy_group: CopyGroup, read: Read, save: Save) -> Router {
    Router::new()
        .route("/admin/groups/{id}/copy", post(copy).with_state(copy_group))
        .route(
            "/admin/routing/defaults",
            get(defaults)
                .with_state(read)
                .merge(put(set_defaults).with_state(save)),
        )
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    pub group_id: Option<String>,
    pub fallback_model: Option<String>,
}

async fn copy(
    State(copy): State<CopyGroup>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    h: HeaderMap,
    Json(name): Json<String>,
) -> Result<Json<String>> {
    let cmd = authenticated(&actor, &h, None, &(group, &name))?;
    let group = group.try_into().map_err(|_| Error::RevisionMismatch)?;
    Ok(Json(
        copy((cmd, group, revision(&h)?, text(name)?))
            .await?
            .get()
            .to_string(),
    ))
}
async fn defaults(State(read): State<Read>, Admin(_): Admin) -> Result<Json<Value>> {
    Ok(Json(read(()).await?))
}
async fn set_defaults(
    State(save): State<Save>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(b): Json<Defaults>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &h, None, &b)?;
    save((
        cmd,
        revision(&h)?,
        b.group_id.as_deref().map(typed_id).transpose()?,
        b.fallback_model,
    ))
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
