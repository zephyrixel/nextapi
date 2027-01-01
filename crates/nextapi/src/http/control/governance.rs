use super::proxies::ProxyPolicy;
use crate::http::{common::*, dto::ErrorCode};
use axum::{
    Router,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use storage::pg::{
    governance::{Policy, Preview, Transfer},
    routing::{Defaults, Publication},
};

pub fn routes() -> Router<Services> {
    Router::new()
        .route("/admin/resources/authorizations", post(authorizations))
        .route("/admin/resources", get(export).post(import))
        .route("/admin/resources/preview", post(preview))
        .route("/admin/accounts/{id}/shadow", post(shadow))
        .route(
            "/admin/accounts/{id}/policy",
            get(account_policy).put(save_policy),
        )
        .route("/admin/accounts/{id}/costs", post(reconcile))
        .route("/admin/groups/{id}/costs", get(costs).post(sample))
        .route("/admin/groups/{id}/policy", get(group_policy).put(publish))
        .route("/admin/groups/{id}/copy", post(copy))
        .route("/admin/routing/defaults", get(defaults).put(set_defaults))
        .route("/public/protocol", get(protocol))
}

async fn export(
    State(inventory): State<storage::PgResourceInventory>,
    Admin(_): Admin,
) -> Result<Json<Transfer>> {
    Ok(Json(inventory.export_resources().await?))
}
fn identifier(s: &str) -> bool {
    (1..=80).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
async fn validate(policy: &ProxyPolicy, b: &Transfer) -> Result<()> {
    let mut names = BTreeSet::new();
    let mut sources = BTreeSet::new();
    let mut proxies = std::collections::BTreeMap::new();
    if !(1..=500).contains(&(b.accounts.len() + b.proxies.len())) {
        return Err(ErrorCode::InvalidInput);
    }
    for p in &b.proxies {
        let allowed = policy.groups(&p.transport, p.fallback.as_deref())?;
        if !p
            .name
            .strip_prefix('@')
            .is_some_and(|n| identifier(n) && !n.contains('.') && n.len() < 40)
            || proxies.insert(&p.name, allowed).is_some()
        {
            return Err(ErrorCode::InvalidInput);
        }
    }
    for a in &b.accounts {
        if !identifier(&a.source)
            || !identifier(&a.external_id)
            || !sources.insert((&a.source, &a.external_id))
            || !names.insert(&a.name)
            || a.groups.is_empty()
            || !policy.supports(&a.platform)
            || !(0..=10000).contains(&a.capacity)
        {
            return Err(ErrorCode::InvalidInput);
        }
        text(a.name.clone())?;
        super::catalog::multiplier(&a.cost_multiplier)?;
        let groups = ids(&a.groups)?;
        if groups.len() > 100 || groups.iter().collect::<BTreeSet<_>>().len() != groups.len() {
            return Err(ErrorCode::InvalidInput);
        }
        if let Some(proxy) = &a.proxy {
            if let Some(allowed) = proxies.get(proxy) {
                if !groups.iter().all(|g| allowed.contains(g)) {
                    return Err(ErrorCode::Forbidden);
                }
            } else {
                policy.check(proxy, &groups).await?;
            }
        }
    }
    Ok(())
}
async fn preview(
    State(governance): State<storage::PgGovernance>,
    State(policy): State<ProxyPolicy>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(batch): Json<Transfer>,
) -> Result<Json<Preview>> {
    validate(&policy, &batch).await?;
    let cmd = command(&actor, &h, "import_resources", None, &batch)?;
    Ok(Json(
        governance
            .preview_resources(actor.id.try_into()?, cmd.fingerprint(), &batch)
            .await?,
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Apply {
    preview_id: String,
    batch: Transfer,
}
async fn import(
    State(governance): State<storage::PgGovernance>,
    State(policy): State<ProxyPolicy>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(input): Json<Apply>,
) -> Result<Json<String>> {
    validate(&policy, &input.batch).await?;
    let cmd = command(&actor, &h, "import_resources", None, &input.batch)?;
    Ok(Json(
        governance
            .import_resources(cmd, id(&input.preview_id)?, input.batch)
            .await?
            .to_string(),
    ))
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shadow {
    name: String,
    quota_dimension: String,
    groups: Vec<String>,
}
async fn shadow(
    State(governance): State<storage::PgGovernance>,
    Admin(actor): Admin,
    Path(parent): Path<i64>,
    h: HeaderMap,
    Json(b): Json<Shadow>,
) -> Result<Json<String>> {
    if !identifier(&b.quota_dimension)
        || b.quota_dimension == "primary"
        || !(1..=100).contains(&b.groups.len())
    {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = command(&actor, &h, "create_shadow", None, &(parent, &b))?;
    Ok(Json(
        governance
            .shadow(
                cmd,
                parent,
                text(b.name)?,
                b.quota_dimension,
                &ids(&b.groups)?,
            )
            .await?
            .to_string(),
    ))
}
async fn account_policy(
    State(reports): State<storage::PgAccountReports>,
    Admin(_): Admin,
    Path(account): Path<i64>,
) -> Result<Json<Value>> {
    Ok(Json(
        reports
            .account_policy(account.try_into().map_err(|_| ErrorCode::NotFound)?)
            .await?,
    ))
}
async fn save_policy(
    State(governance): State<storage::PgGovernance>,
    Admin(actor): Admin,
    Path(account): Path<i64>,
    h: HeaderMap,
    Json(b): Json<Policy>,
) -> Result<StatusCode> {
    providers::oauth::override_headers(&b.headers, i64::MAX, i64::MAX)?;
    ledger::charge::usd(&b.upstream_rate).map_err(|_| ErrorCode::InvalidInput)?;
    let cmd = command(&actor, &h, "account_policy", Some(account), &b)?;
    governance.set_account_policy(cmd, revision(&h)?, b).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn costs(
    State(reports): State<storage::PgAccountReports>,
    Admin(_): Admin,
    Path(group): Path<i64>,
) -> Result<Json<Vec<Value>>> {
    let Ok(group) = group.try_into() else {
        return Ok(Json(Vec::new()));
    };
    Ok(Json(reports.cost_report(group).await?))
}
async fn sample(
    State(reports): State<storage::PgAccountReports>,
    State(governance): State<storage::PgGovernance>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    h: HeaderMap,
    Json(accounts): Json<Vec<String>>,
) -> Result<Json<Vec<Value>>> {
    if !(1..=100).contains(&accounts.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = command(&actor, &h, "sample_costs", Some(group), &accounts)?;
    governance
        .sample_costs(cmd, group, &ids(&accounts)?)
        .await?;
    Ok(Json(reports.cost_report(group.try_into()?).await?))
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    call_id: String,
    invoice_line: String,
    paid: String,
}
async fn reconcile(
    State(governance): State<storage::PgGovernance>,
    Admin(actor): Admin,
    Path(account): Path<i64>,
    h: HeaderMap,
    Json(receipt): Json<Receipt>,
) -> Result<StatusCode> {
    if !identifier(&receipt.invoice_line) {
        return Err(ErrorCode::InvalidInput);
    }
    let paid = ledger::charge::usd(&receipt.paid).map_err(|_| ErrorCode::InvalidInput)?;
    if paid.atoms() < 0 {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = command(&actor, &h, "reconcile_cost", Some(account), &receipt)?;
    governance
        .reconcile_sample(
            cmd,
            typed_id(&receipt.call_id)?,
            &receipt.invoice_line,
            &paid,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn group_policy(
    State(routing): State<storage::PgRouting>,
    Admin(_): Admin,
    Path(group): Path<i64>,
) -> Result<Json<Value>> {
    Ok(Json(
        routing
            .group_policy(group.try_into().map_err(|_| ErrorCode::NotFound)?)
            .await?,
    ))
}
async fn publish(
    State(routing): State<storage::PgRoutingAdmin>,
    State(model_routes): State<crate::routing::ModelRoutes>,
    State(policy): State<ProxyPolicy>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    h: HeaderMap,
    Json(b): Json<Publication>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &h, "publish_routes", Some(group), &b)?;
    let mut keys = BTreeSet::new();
    if b.rules.len() > 128 || (!b.mixed && !b.rules.is_empty()) {
        return Err(ErrorCode::InvalidInput);
    }
    for r in &b.rules {
        if r.endpoint != "*" {
            super::catalog::profiles(&r.endpoint)?;
        }
        if r.endpoint == "images"
            || !keys.insert((&r.endpoint, &r.pattern, r.prefix, r.priority))
            || r.platforms.is_empty()
            || !r.platforms.iter().all(|p| policy.supports(p))
            || r.platforms.iter().collect::<BTreeSet<_>>().len() != r.platforms.len()
        {
            return Err(ErrorCode::InvalidInput);
        }
        text(r.pattern.clone())?;
        if let Some(alias) = &r.rewrite {
            text(alias.clone())?;
            if b.rules
                .iter()
                .any(|other| other.rewrite.is_some() && other.pattern == *alias)
                || !r
                    .platforms
                    .iter()
                    .all(|p| model_routes.model(p, alias).is_some())
            {
                return Err(ErrorCode::Unsatisfied);
            }
        }
    }
    routing.publish_routes(cmd, revision(&h)?, b).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn copy(
    State(routing): State<storage::PgRoutingAdmin>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    h: HeaderMap,
    Json(name): Json<String>,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "copy_group", None, &(group, &name))?;
    Ok(Json(
        routing
            .copy_group(
                cmd,
                group.try_into().map_err(|_| ErrorCode::RevisionMismatch)?,
                revision(&h)?,
                &text(name)?,
            )
            .await?
            .get()
            .to_string(),
    ))
}
async fn defaults(
    State(routing): State<storage::PgRouting>,
    Admin(_): Admin,
) -> Result<Json<Value>> {
    Ok(Json(routing.routing_defaults().await?))
}
async fn set_defaults(
    State(routing): State<storage::PgRoutingAdmin>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(b): Json<Defaults>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &h, "routing_defaults", None, &b)?;
    routing
        .set_defaults(
            cmd,
            revision(&h)?,
            b.group_id.as_deref().map(typed_id).transpose()?,
            b.fallback_model,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn protocol(State(integrations): State<crate::integrations::Configured>) -> Json<Value> {
    Json(json!({"versions":integrations.as_ref().and_then(|c|c.protocol.as_ref())}))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    account_id: String,
    revision: String,
    provider: String,
    material: providers::oauth::Tokens,
}
async fn authorizations(
    State(verification): State<super::factors::Verification>,
    State(governance): State<storage::PgGovernance>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(b): Json<Vec<Replacement>>,
) -> Result<Json<String>> {
    let cfg = verification
        .integrations
        .as_ref()
        .ok_or(ErrorCode::Unsatisfied)?;
    if !(1..=100).contains(&b.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    super::factors::sensitive(&verification, actor.id, &h).await?;
    let cmd = command(&actor, &h, "update_authorizations", None, &b)?;
    let mut rows = Vec::with_capacity(b.len());
    let mut seen = BTreeSet::new();
    for r in b {
        let account = id(&r.account_id)?;
        if !seen.insert(account) {
            return Err(ErrorCode::InvalidInput);
        }
        let provider = cfg.oauth.get(&r.provider).ok_or(ErrorCode::InvalidInput)?;
        let platform = provider.upstream().ok_or(ErrorCode::InvalidInput)?;
        if r.material.access_token.trim().is_empty() {
            return Err(ErrorCode::InvalidInput);
        }
        let expires = r
            .material
            .expires_at
            .filter(|t| *t > chrono::Utc::now())
            .ok_or(ErrorCode::InvalidInput)?;
        let sealed = cfg.seal(
            format!("{account}/{}", provider.namespace()).as_bytes(),
            serde_json::to_vec(&r.material).map_err(|_| ErrorCode::InvalidInput)?,
        )?;
        rows.push(storage::pg::governance::Replacement {
            account,
            revision: id(&r.revision)?,
            provider: r.provider,
            platform: platform.into(),
            sealed,
            expires,
        });
    }
    Ok(Json(
        governance
            .replace_authorizations(cmd, rows)
            .await?
            .to_string(),
    ))
}
