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
    State(app): State<Services>,
    Admin(_): Admin,
    Path(account): Path<i64>,
) -> Result<Json<MonitorView>> {
    let (plan, samples) = app.store.monitor(account).await?;
    let mut proxies = Vec::new();
    if let Some(config) = app.integrations() {
        for r in app.store.proxy_routes().await? {
            if let Ok((active, _)) = config.resolve_route(&r, &plan.groups) {
                proxies.push(ProxyOption {
                    name: r.name.clone(),
                    active: active.into(),
                    expires_at: r.expires_at.map(|t| t.to_rfc3339()),
                });
            }
        }
        for (name, proxy) in &config.proxies {
            if let Ok((active, _)) = config.proxy(name, &plan.groups) {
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
    State(app): State<Services>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<AccountPolicy>,
) -> Result<StatusCode> {
    let config = app.integrations().ok_or(ErrorCode::Unsatisfied)?;
    if !(1..=100).contains(&body.accounts.len())
        || body.seconds.is_some_and(|s| !(60..=600).contains(&s))
    {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = command(actor.id, &headers, "set_account_policy", None, &body)?;
    let mut accounts = Vec::new();
    let mut revisions = Vec::new();
    for item in &body.accounts {
        accounts.push(id(&item.id)?);
        revisions.push(id(&item.revision)?);
    }
    // '*' selects a concrete transport once. set_policy rechecks revisions
    // and the complete membership of every target before committing.
    let proxy_name = if body.proxy.as_deref() == Some("*") {
        if app.store.replay(&cmd).await?.is_some() {
            return Ok(StatusCode::NO_CONTENT);
        }
        let groups = app.store.proxy_groups(&accounts).await?;
        let names: Vec<_> = config
            .proxies
            .keys()
            .filter(|name| {
                config
                    .proxy(name, &groups)
                    .is_ok_and(|(active, _)| active == *name)
            })
            .cloned()
            .collect();
        let best = app
            .store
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
    let mut allowed = &[][..];
    if let Some(name) = &proxy_name {
        if name.starts_with('@') {
            let route = app.store.proxy_route(name).await?;
            let primary = config
                .proxies
                .get(&route.transport)
                .ok_or(ErrorCode::InvalidInput)?;
            config.resolve_route(&route, &primary.groups)?;
            allowed = &primary.groups;
        } else {
            let proxy = config.proxies.get(name).ok_or(ErrorCode::InvalidInput)?;
            config.proxy(name, &proxy.groups)?;
            allowed = &proxy.groups;
        }
    }
    let paused_until = body.paused_until.as_deref().map(instant).transpose()?;
    app.store
        .set_policy(
            cmd,
            actor.revision,
            storage::pg::monitor::Policy {
                accounts: &accounts,
                revisions: &revisions,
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
    State(app): State<Services>,
    Admin(actor): Admin,
    Path(account): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<ModelSync>,
) -> Result<StatusCode> {
    let cmd = command(actor.id, &headers, "sync_models", Some(account), &body)?;
    app.store
        .sync_models(cmd, actor.revision, body.models, instant(&body.sampled)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
