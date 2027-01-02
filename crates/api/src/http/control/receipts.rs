use crate::http::{
    dto::Reference,
    error::{Error, ErrorEnvelope},
    session::User,
};
type OperationResults = crate::http::Operation<(core_types::UserId, String, String), i64>;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::get,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OperationView {
    pub id: String,
    pub operation: String,
    pub status: String,
    pub resource: Option<Reference>,
}

#[utoipa::path(
    get, path = "/api/v2/operations/{id}", operation_id = "getOperation",
    params(("id" = String, Path), ("operation" = String, Query)),
    responses(
        (status = 200, body = OperationView),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_operation(
    State(results): State<OperationResults>,
    User(actor): User,
    Path(id): Path<String>,
    Query(q): Query<OperationQuery>,
) -> Result<Json<OperationView>, Error> {
    let resource = results((actor.id.try_into()?, q.operation.clone(), id.clone())).await?;
    Ok(Json(OperationView {
        id,
        operation: q.operation,
        status: "committed".into(),
        resource: Some(Reference {
            id: resource.to_string(),
            revision: "1".into(),
        }),
    }))
}
#[derive(serde::Deserialize)]
pub struct OperationQuery {
    operation: String,
}

pub fn routes(results: OperationResults) -> Router {
    Router::new().route("/operations/{id}", get(get_operation).with_state(results))
}
