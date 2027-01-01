use crate::http::{
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{Admin, digest},
    write,
};
use application::audit::{Audit, Entry, Retention};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::get as route_get,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AuditPolicy {
    revision: String,
    /// Null keeps all events. A write must explicitly choose a retention policy.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true, minimum = 30, maximum = 3650)]
    retention_days: Option<i32>,
}

#[derive(Serialize, ToSchema)]
pub struct AuditEvent {
    id: String,
    actor: Option<String>,
    action: String,
    subject: String,
    created_at: String,
}

impl From<Entry> for AuditEvent {
    fn from(row: Entry) -> Self {
        Self {
            id: row.id.to_string(),
            actor: row.actor.map(|a| a.to_string()),
            action: row.action,
            subject: row.subject.to_string(),
            created_at: row.created_at.to_rfc3339(),
        }
    }
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuditQuery {
    before: Option<String>,
    limit: Option<u8>,
}

#[utoipa::path(get,path="/api/v2/admin/audit",operation_id="listAudit", tag = "audit",
    params(AuditQuery),responses((status=200,body=Page<AuditEvent>),(status="default",body=ErrorEnvelope)))]
pub async fn list<S: Audit>(
    State(audit): State<S>,
    Admin(_): Admin,
    Query(query): Query<AuditQuery>,
) -> Result<Json<Page<AuditEvent>>> {
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(Error::InvalidInput);
    }
    let before = query.before.as_deref().map(write::id).transpose()?;
    let items = audit
        .audit_entries(before, None, i64::from(limit) + 1)
        .await?;
    Ok(Json(Page::with_cursor(
        items.into_iter().map(AuditEvent::from),
        usize::from(limit),
        |event| event.id.clone(),
    )))
}

#[utoipa::path(get,path="/api/v2/admin/audit/{id}",operation_id="getAudit", tag = "audit",
    params(("id"=String,Path)),responses((status=200,body=AuditEvent),(status="default",body=ErrorEnvelope)))]
pub async fn get<S: Audit>(
    State(audit): State<S>,
    Admin(_): Admin,
    Path(key): Path<String>,
) -> Result<Json<AuditEvent>> {
    let event = audit
        .audit_entries(None, Some(write::id(&key)?), 1)
        .await?
        .pop()
        .ok_or(Error::NotFound)?;
    Ok(Json(event.into()))
}

#[utoipa::path(get,path="/api/v2/admin/audit/retention",operation_id="auditPolicy", tag = "audit",
    responses((status=200,body=AuditPolicy),(status="default",body=ErrorEnvelope)))]
pub async fn policy<S: Audit>(
    State(audit): State<S>,
    Admin(_): Admin,
) -> Result<Json<AuditPolicy>> {
    let policy = audit.audit_policy().await?;
    Ok(Json(AuditPolicy {
        revision: policy.revision,
        retention_days: policy.retention_days,
    }))
}

#[utoipa::path(put,path="/api/v2/admin/audit/retention",operation_id="saveAuditPolicy", tag = "audit",
    params(("Idempotency-Key"=String,Header)),request_body=AuditPolicy,
    responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn update_policy<S: Audit>(
    State(audit): State<S>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<AuditPolicy>,
) -> Result<Json<String>> {
    let cmd = write::authenticated(&actor, &h, None, &body)?;
    let id = audit
        .save_audit_policy(
            cmd,
            Retention {
                revision: body.revision,
                retention_days: body.retention_days,
            },
        )
        .await?;
    Ok(Json(id.to_string()))
}

#[derive(Serialize, ToSchema)]
pub struct Compliance {
    notice: String,
    revision: String,
    confirmed_at: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Confirmation {
    revision: String,
}

fn notice(value: &Option<String>) -> Result<&str> {
    value.as_deref().ok_or(Error::NotFound)
}

#[utoipa::path(get,path="/api/v2/admin/compliance",operation_id="getCompliance", tag = "audit",
    responses((status=200,body=Compliance),(status="default",body=ErrorEnvelope)))]
pub async fn compliance<S: Audit>(
    State((integrations, audit)): State<(Option<String>, S)>,
    Admin(actor): Admin,
) -> Result<Json<Compliance>> {
    let notice = notice(&integrations)?;
    let revision = digest(notice);
    let confirmed = audit.confirmation(actor.id, &revision).await?;
    Ok(Json(Compliance {
        notice: notice.to_owned(),
        revision: hex::encode(revision),
        confirmed_at: confirmed.map(|at| at.to_rfc3339()),
    }))
}

#[utoipa::path(post,path="/api/v2/admin/compliance",operation_id="confirmCompliance", tag = "audit",
    request_body=Confirmation,responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn confirm<S: Audit>(
    State((integrations, audit)): State<(Option<String>, S)>,
    Admin(actor): Admin,
    Json(body): Json<Confirmation>,
) -> Result<StatusCode> {
    let revision = digest(notice(&integrations)?);
    if body.revision != hex::encode(&revision) {
        return Err(Error::RevisionMismatch);
    }
    audit.confirm_notice(&actor, &revision).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes<S: Audit>(audit: S, compliance_notice: Option<String>) -> Router {
    Router::new()
        .route(
            "/admin/audit",
            route_get(list::<S>).with_state(audit.clone()),
        )
        .route(
            "/admin/audit/{id}",
            route_get(self::get::<S>).with_state(audit.clone()),
        )
        .route(
            "/admin/audit/retention",
            route_get(policy::<S>)
                .put(update_policy::<S>)
                .with_state(audit.clone()),
        )
        .route(
            "/admin/compliance",
            route_get(compliance::<S>)
                .post(confirm::<S>)
                .with_state((compliance_notice, audit)),
        )
}
