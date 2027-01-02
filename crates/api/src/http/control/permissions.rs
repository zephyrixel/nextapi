use crate::http::{
    Operation,
    dto::Reference,
    error::{Error, ErrorEnvelope},
    session::Admin,
    write::{authenticated, ids, revision},
};
use access::policy::Permissions;
use application::write::AuthenticatedWrite;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::put,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Delegate = Operation<(AuthenticatedWrite, i64, i64, Permissions), i64>;
type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Delegation {
    pub actions: Vec<String>,
    /// Required only for batch scheduling. Include every affected group.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub batch_group_ids: Vec<String>,
    /// Required for delegated review access, independently of scheduling groups.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_group_ids: Vec<String>,
    /// Merchant instances for delegated order reads and refund approvals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order_instance_ids: Vec<String>,
    /// Wallet owners for reconciliation, including personal quota windows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reconciliation_owner_ids: Vec<String>,
    /// Delegated settings access requires explicit site, billing or gateway sections.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setting_sections: Vec<String>,
}

#[utoipa::path(put,path="/api/v2/admin/users/{id}/permissions",tag="identity",operation_id="setPermissions",
 params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),
 request_body=Delegation,responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn set_permissions(
    State(delegate): State<Delegate>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<Delegation>,
) -> Result<Json<Reference>> {
    let expected = revision(&headers)?;
    let cmd = authenticated(&actor, &headers, Some(id), &(id, &body))?;
    let next = delegate((
        cmd,
        id,
        expected,
        Permissions {
            scopes: body.actions,
            setting_sections: body.setting_sections,
            batch_groups: ids(&body.batch_group_ids)?,
            reconciliation_owners: ids(&body.reconciliation_owner_ids)?,
            order_instances: ids(&body.order_instance_ids)?,
            review_groups: ids(&body.review_group_ids)?,
        },
    ))
    .await?;
    Ok(Json(Reference {
        id: id.to_string(),
        revision: next.to_string(),
    }))
}

pub fn routes(delegate: Delegate) -> Router {
    Router::new().route(
        "/admin/users/{id}/permissions",
        put(set_permissions).with_state(delegate),
    )
}
