use crate::http::{
    Operation,
    dto::datetime as instant,
    error::{Error, ErrorEnvelope},
    session::Admin,
    write::{authenticated as authenticated_write, id, typed_id},
};
use application::{resources::PolicyChange, write::AuthenticatedWrite};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, put},
};
use pool::resources::checks::Report;
type Result<T> = std::result::Result<T, Error>;
type Monitor = Operation<core_types::AccountId, Report>;
type Apply = Operation<PolicyChange, ()>;
type SyncModels = Operation<
    (
        AuthenticatedWrite,
        i64,
        Vec<String>,
        chrono::DateTime<chrono::Utc>,
    ),
    (),
>;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct ProbeSample {
    at: String,
    origin: String,
    status: String,
    duration_ms: i32,
    proxy: Option<String>,
    directory: String,
    quota_source: Option<String>,
    remaining_percent: Option<i32>,
    quota_unit: Option<String>,
    quota_value: Option<String>,
    resets_at: Option<String>,
    fresh: bool,
}

#[derive(Serialize, ToSchema)]
pub struct MonitorView {
    candidate_revision: String,
    snapshot_revision: Option<String>,
    rebuilt_at: Option<String>,
    revision: String,
    proxy: Option<String>,
    proxies: Vec<ProxyOption>,
    seconds: Option<i32>,
    paused_until: Option<String>,
    next: Option<String>,
    applied: Option<Vec<String>>,
    proposed: Option<Vec<String>>,
    sampled: Option<String>,
    samples: Vec<ProbeSample>,
}

#[derive(Serialize, ToSchema)]
pub struct ProxyOption {
    name: String,
    active: String,
    expires_at: Option<String>,
}

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}/monitor",operation_id="accountMonitor",params(("id"=String,Path)),
 responses((status=200,body=MonitorView),(status="default",body=ErrorEnvelope)))]
pub async fn monitor(
    State(report): State<Monitor>,
    Admin(_): Admin,
    Path(account): Path<i64>,
) -> Result<Json<MonitorView>> {
    let Report {
        plan,
        samples,
        proxies,
    } = report(account.try_into().map_err(|_| Error::NotFound)?).await?;
    let proxies = proxies
        .into_iter()
        .map(|r| ProxyOption {
            name: r.name,
            active: r.active,
            expires_at: r.expires_at.map(|t| t.to_rfc3339()),
        })
        .collect();
    Ok(Json(MonitorView {
        candidate_revision: plan.candidate_revision.to_string(),
        snapshot_revision: plan.snapshot_revision.map(|r| r.to_string()),
        rebuilt_at: plan.rebuilt_at.map(|t| t.to_rfc3339()),
        revision: plan.revision.to_string(),
        proxy: plan.proxy,
        proxies,
        seconds: plan.seconds,
        next: plan.next.map(|t| t.to_rfc3339()),
        paused_until: plan.paused_until.map(|t| t.to_rfc3339()),
        applied: plan.applied,
        proposed: plan.proposed,
        sampled: plan.sampled.map(|t| t.to_rfc3339()),
        samples: samples
            .into_iter()
            .map(|s| ProbeSample {
                at: s.at.to_rfc3339(),
                origin: s.origin,
                status: s.status,
                duration_ms: s.duration_ms,
                proxy: s.proxy,
                directory: s.directory,
                quota_source: s.source,
                remaining_percent: s.remaining,
                quota_unit: s.quota_unit,
                quota_value: s.quota_value,
                resets_at: s.resets_at.map(|t| t.to_rfc3339()),
                fresh: s.fresh,
            })
            .collect(),
    }))
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountPolicy {
    accounts: Vec<crate::http::dto::Reference>,
    #[schema(required = true)]
    proxy: Option<String>,
    #[schema(required = true)]
    seconds: Option<i32>,
    #[schema(required = true)]
    paused_until: Option<String>,
}
#[utoipa::path(put,path="/api/v2/admin/accounts/policy",operation_id="setAccountPolicy",params(("Idempotency-Key"=String,Header)),request_body=AccountPolicy,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn policy(
    State(apply): State<Apply>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<AccountPolicy>,
) -> Result<StatusCode> {
    let cmd = authenticated_write(&actor, &headers, None, &body)?;
    let accounts = body
        .accounts
        .iter()
        .map(|item| Ok((typed_id(&item.id)?, id(&item.revision)?)))
        .collect::<Result<_>>()?;
    apply(PolicyChange {
        write: cmd,
        accounts,
        proxy: body.proxy,
        seconds: body.seconds,
        paused_until: body.paused_until.as_deref().map(instant).transpose()?,
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelSync {
    models: Vec<String>,
    sampled: String,
}
#[utoipa::path(put,path="/api/v2/admin/accounts/{id}/models",operation_id="applyModelDirectory",params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=ModelSync,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn sync(
    State(sync): State<SyncModels>,
    Admin(actor): Admin,
    Path(account): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<ModelSync>,
) -> Result<StatusCode> {
    let cmd = authenticated_write(&actor, &headers, Some(account), &body)?;
    sync((cmd, account, body.models, instant(&body.sampled)?)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes(report: Monitor, apply: Apply, models: SyncModels) -> Router {
    Router::new()
        .route(
            "/admin/accounts/{id}/monitor",
            get(monitor).with_state(report),
        )
        .route("/admin/accounts/policy", put(policy).with_state(apply))
        .route("/admin/accounts/{id}/models", put(sync).with_state(models))
}
