use super::proxies::ProxyPolicy;
use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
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
    State((reports, inventory, policy)): State<(
        storage::PgAccountReports,
        storage::PgResourceInventory,
        ProxyPolicy,
    )>,
    Admin(_): Admin,
    Path(account): Path<i64>,
) -> Result<Json<MonitorView>> {
    let (plan, samples) = reports
        .monitor(account.try_into().map_err(|_| ErrorCode::NotFound)?)
        .await?;
    let mut proxies = Vec::new();
    if let Some(config) = policy.config() {
        for r in inventory.proxy_routes().await? {
            if let Ok((active, _)) = config.connections.resolve_route(&r, &plan.groups) {
                proxies.push(ProxyOption {
                    name: r.name.clone(),
                    active: active.into(),
                    expires_at: r.expires_at.and_then(|at| chrono::DateTime::from_timestamp_micros(at.as_micros())).map(|t| t.to_rfc3339()),
                });
            }
        }
        for (name, proxy) in &config.connections.proxies {
            if let Ok((active, _)) = config.connections.proxy(name, &plan.groups) {
                proxies.push(ProxyOption {
                    name: name.clone(),
                    active: active.into(),
                    expires_at: proxy.expires_at.map(|t| t.to_rfc3339()),
                })
            }
        }
    }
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
    State((governance, inventory, results, policy)): State<(
        storage::PgGovernance,
        storage::PgResourceInventory,
        storage::PgOperationResults,
        ProxyPolicy,
    )>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<AccountPolicy>,
) -> Result<StatusCode> {
    let config = policy.configured()?;
    if !(1..=100).contains(&body.accounts.len())
        || body.seconds.is_some_and(|s| !(60..=600).contains(&s))
    {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = authenticated_write(&actor, &headers, None, &body)?;
    let accounts = body
        .accounts
        .iter()
        .map(|item| Ok((typed_id(&item.id)?, id(&item.revision)?)))
        .collect::<Result<_>>()?;
    // '*' selects a concrete transport once. set_policy rechecks revisions
    // and the complete membership of every target before committing.
    let proxy_name = if body.proxy.as_deref() == Some("*") {
        if results.replay_account_policy(&cmd).await?.is_some() {
            return Ok(StatusCode::NO_CONTENT);
        }
        let groups = inventory.proxy_groups(&accounts).await?;
        let names: Vec<_> = config
            .connections
            .proxies
            .keys()
            .filter(|name| {
                config
                    .connections
                    .proxy(name, &groups)
                    .is_ok_and(|(active, _)| active == *name)
            })
            .cloned()
            .collect();
        let best = inventory
            .proxy_quality(&names)
            .await?
            .into_iter()
            .filter(|q| q.succeeded > 0)
            .min_by(|a, b| {
                (i128::from(b.succeeded) * i128::from(a.samples))
                    .cmp(&(i128::from(a.succeeded) * i128::from(b.samples)))
                    .then_with(|| a.p95.cmp(&b.p95))
                    .then_with(|| a.name.cmp(&b.name))
            })
            .ok_or(ErrorCode::Unsatisfied)?;
        Some(best.name)
    } else {
        body.proxy
    };
    let allowed = match &proxy_name {
        Some(name) => policy.allowed_groups(name).await?,
        None => &[],
    };
    let paused_until = body.paused_until.as_deref().map(instant).transpose()?;
    governance
        .set_policy(
            cmd,
            storage::pg::monitor::Policy {
                accounts: &accounts,
                proxy: proxy_name.as_deref(),
                allowed,
                seconds: body.seconds,
                paused_until,
            },
        )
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
    State(governance): State<storage::PgGovernance>,
    Admin(actor): Admin,
    Path(account): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<ModelSync>,
) -> Result<StatusCode> {
    let cmd = authenticated_write(&actor, &headers, Some(account), &body)?;
    governance
        .sync_models(cmd, account, body.models, instant(&body.sampled)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
