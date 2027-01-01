use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope, Page},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use storage::pg::audit::{AuditPolicy, Entry};
use utoipa::ToSchema;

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

#[utoipa::path(get,path="/api/v2/admin/audit",operation_id="listAudit",
    params(AuditQuery),responses((status=200,body=Page<AuditEvent>),(status="default",body=ErrorEnvelope)))]
pub async fn list(
    State(audit): State<storage::PgAudit>,
    Admin(_): Admin,
    Query(query): Query<AuditQuery>,
) -> Result<Json<Page<AuditEvent>>> {
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ErrorCode::InvalidInput);
    }
    let before = query.before.as_deref().map(id).transpose()?;
    let mut items = audit
        .audit_entries(before, None, i64::from(limit) + 1)
        .await?;
    let next_cursor = if items.len() > usize::from(limit) {
        items.pop();
        items.last().map(|e| e.id.to_string())
    } else {
        None
    };
    Ok(Json(Page {
        items: items.into_iter().map(AuditEvent::from).collect(),
        as_of: Utc::now().to_rfc3339(),
        next_cursor,
    }))
}

#[utoipa::path(get,path="/api/v2/admin/audit/{id}",operation_id="getAudit",
    params(("id"=String,Path)),responses((status=200,body=AuditEvent),(status="default",body=ErrorEnvelope)))]
pub async fn get(
    State(audit): State<storage::PgAudit>,
    Admin(_): Admin,
    Path(key): Path<String>,
) -> Result<Json<AuditEvent>> {
    let event = audit
        .audit_entries(None, Some(id(&key)?), 1)
        .await?
        .pop()
        .ok_or(ErrorCode::NotFound)?;
    Ok(Json(event.into()))
}

#[utoipa::path(get,path="/api/v2/admin/audit/retention",operation_id="auditPolicy",
    responses((status=200,body=AuditPolicy),(status="default",body=ErrorEnvelope)))]
pub async fn policy(
    State(audit): State<storage::PgAudit>,
    Admin(_): Admin,
) -> Result<Json<AuditPolicy>> {
    Ok(Json(audit.audit_policy().await?))
}

#[utoipa::path(put,path="/api/v2/admin/audit/retention",operation_id="saveAuditPolicy",
    params(("Idempotency-Key"=String,Header)),request_body=AuditPolicy,
    responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn update_policy(
    State(audit): State<storage::PgAudit>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<AuditPolicy>,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "audit_retention", None, &body)?;
    let id = audit.save_audit_policy(cmd, body).await?;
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

fn notice(integrations: &crate::integrations::Configured) -> Result<&str> {
    integrations
        .as_ref()
        .and_then(|config| config.compliance_notice.as_deref())
        .ok_or(ErrorCode::NotFound)
}

#[utoipa::path(get,path="/api/v2/admin/compliance",operation_id="getCompliance",
    responses((status=200,body=Compliance),(status="default",body=ErrorEnvelope)))]
pub async fn compliance(
    State(integrations): State<crate::integrations::Configured>,
    State(audit): State<storage::PgAudit>,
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

#[utoipa::path(post,path="/api/v2/admin/compliance",operation_id="confirmCompliance",
    request_body=Confirmation,responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn confirm(
    State(integrations): State<crate::integrations::Configured>,
    State(audit): State<storage::PgAudit>,
    Admin(actor): Admin,
    Json(body): Json<Confirmation>,
) -> Result<StatusCode> {
    let revision = digest(notice(&integrations)?);
    if body.revision != hex::encode(&revision) {
        return Err(ErrorCode::RevisionMismatch);
    }
    audit.confirm_notice(&actor, &revision).await?;
    Ok(StatusCode::NO_CONTENT)
}
