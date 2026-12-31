//! Authorization leases, manual probes and scheduled refreshes.
use crate::http::control::state::{AccountBindings, AccountReports, Catalog};
use crate::{
    http::{
        common::*,
        dto::{ErrorCode, ErrorEnvelope},
    },
    integrations::Integrations,
};
use axum::extract::FromRef;
use chrono::{Duration, Utc};
use core_types::AccountId;
use providers::oauth::Error;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use storage::pg::oauth::Authorization;
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct Health {
    status: String,
    expires_at: String,
    checked_at: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct AuthorizationStatus {
    health: Health,
    pauses: Vec<ModelPause>,
}

#[derive(Serialize, ToSchema)]
pub struct ModelPause {
    model: String,
    reason: String,
    retry_at: Option<String>,
}

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}/authorization",operation_id="authorizationStatus",
    params(("id"=String,Path)),responses((status=200,body=AuthorizationStatus),(status="default",body=ErrorEnvelope)))]
pub async fn status(
    State(AccountReports(reports)): State<AccountReports>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<AuthorizationStatus>> {
    let (state, pauses) = reports
        .authorization_status(id.try_into().map_err(|_| ErrorCode::NotFound)?)
        .await?;
    Ok(Json(AuthorizationStatus {
        health: Health {
            status: state.health,
            expires_at: state.expires_at.to_rfc3339(),
            checked_at: state.checked_at.map(|t| t.to_rfc3339()),
        },
        pauses: pauses
            .into_iter()
            .map(|p| ModelPause {
                model: p.model,
                reason: p.reason,
                retry_at: p.retry_at.map(|t| t.to_rfc3339()),
            })
            .collect(),
    }))
}

#[derive(Clone)]
pub struct Outbound {
    config: Option<Arc<Integrations>>,
    egress: storage::PgAccountEgress,
    routes: storage::ProxyRoutes,
}

impl FromRef<Services> for Outbound {
    fn from_ref(app: &Services) -> Self {
        Self {
            config: app.integrations().cloned(),
            egress: app.account_egress.clone(),
            routes: app.proxy_routes.clone(),
        }
    }
}

#[derive(Clone)]
pub struct Checks {
    outbound: Outbound,
    checks: storage::PgAccountChecks,
    shutdown: CancellationToken,
    tasks: TaskTracker,
}

impl FromRef<Services> for Checks {
    fn from_ref(app: &Services) -> Self {
        Self {
            outbound: Outbound::from_ref(app),
            checks: app.account_checks.clone(),
            shutdown: app.shutdown.clone(),
            tasks: app.tasks.clone(),
        }
    }
}

enum Check {
    Probe,
    Refresh,
    Scheduled,
}

#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/health",operation_id="checkAccount",
    params(("id"=String,Path)),responses((status=200,body=Health),(status="default",body=ErrorEnvelope)))]
pub async fn check(
    State(runner): State<Checks>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Health>> {
    runner.supervise(id, Check::Probe).await.map(Json)
}
#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/refresh",operation_id="refreshAccount",
    params(("id"=String,Path)),responses((status=200,body=Health),(status="default",body=ErrorEnvelope)))]
pub async fn refresh(
    State(runner): State<Checks>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Health>> {
    runner.supervise(id, Check::Refresh).await.map(Json)
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RefreshBatch {
    account_ids: Vec<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RefreshResult {
    Checked {
        account_id: String,
        health: Health,
    },
    Rejected {
        account_id: String,
        error: ErrorCode,
    },
}

#[utoipa::path(post,path="/api/v2/admin/accounts/refresh",operation_id="refreshAccounts",
    request_body=RefreshBatch, responses((status=200,body=Vec<RefreshResult>),(status="default",body=ErrorEnvelope)))]
pub async fn refresh_batch(
    State(runner): State<Checks>,
    Admin(_): Admin,
    Json(batch): Json<RefreshBatch>,
) -> Result<Json<Vec<RefreshResult>>> {
    if !(1..=16).contains(&batch.account_ids.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    let ids = typed_ids::<AccountId>(&batch.account_ids)?;
    if ids.iter().collect::<std::collections::BTreeSet<_>>().len() != ids.len() {
        return Err(ErrorCode::InvalidInput);
    }
    let mut results = Vec::with_capacity(ids.len());
    for group in ids.chunks(4) {
        let mut checks = Vec::new();
        for &account in group {
            checks.push((
                account.get().to_string(),
                runner.spawn(account, Check::Refresh),
            ));
        }
        for (account_id, check) in checks {
            results.push(match check.await.map_err(|_| ErrorCode::Unavailable)? {
                Ok(health) => RefreshResult::Checked { account_id, health },
                Err(error) => RefreshResult::Rejected { account_id, error },
            });
        }
    }
    Ok(Json(results))
}

#[utoipa::path(delete,path="/api/v2/admin/accounts/{id}/authorization",operation_id="disconnectAccount",
    params(("id"=String,Path)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn disconnect(
    State(AccountBindings(bindings)): State<AccountBindings>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    bindings
        .revoke_authorization(
            actor.id.try_into()?,
            actor.revision,
            id.try_into().map_err(|_| ErrorCode::NotFound)?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn probe(
    checks: &storage::PgAccountChecks,
    config: &Integrations,
    auth: &mut Authorization,
    provider: &providers::oauth::Provider,
    force: bool,
) -> Result<providers::oauth::Tokens, Error> {
    let context = format!("{}/{}", auth.account_id, provider.namespace());
    let mut tokens = config.tokens(auth.account_id, provider, std::mem::take(&mut auth.sealed))?;
    if provider.direct() {
        if auth.expires_at <= Utc::now() + Duration::seconds(30) {
            return Err(Error::Revoked);
        }
        provider.check(&tokens).await?;
        return Ok(tokens);
    }
    if !force && auth.expires_at > Utc::now() + Duration::minutes(2) {
        match provider.check(&tokens).await {
            Err(Error::Revoked) => {}
            result => return result.map(|_| tokens),
        }
    }
    tokens = provider.refresh(&tokens).await?;
    auth.sealed = config.seal(
        context.as_bytes(),
        serde_json::to_vec(&tokens).map_err(|_| Error::Invalid)?,
    )?;
    auth.expires_at = tokens.expires_at.ok_or(Error::Invalid)?;
    checks
        .save_rotation(auth)
        .await
        .map_err(|_| Error::Unavailable)?;
    provider.check(&tokens).await?;
    Ok(tokens)
}

impl Checks {
    fn spawn(&self, account: AccountId, mode: Check) -> tokio::task::JoinHandle<Result<Health>> {
        let runner = self.clone();
        self.tasks
            .spawn(async move { runner.inspect(account, mode).await })
    }

    async fn supervise(&self, id: i64, mode: Check) -> Result<Health> {
        self.spawn(id.try_into().map_err(|_| ErrorCode::Conflict)?, mode)
            .await
            .map_err(|_| ErrorCode::Unavailable)?
    }

    async fn inspect(&self, account: AccountId, mode: Check) -> Result<Health> {
        let config = self.outbound.config.as_deref().ok_or(ErrorCode::NotFound)?;
        if self.shutdown.is_cancelled() {
            return Err(ErrorCode::Unavailable);
        }
        let mut auth = self
            .checks
            .claim_authorization(account, matches!(mode, Check::Scheduled))
            .await?;
        let started = std::time::Instant::now();
        let mut proxy = None;
        let mut models = None;
        let mut quota = None;
        let mut directory = "disabled";
        let mut quota_source = None;
        let result = async {
            let client = config.oauth.get(&auth.provider).ok_or(Error::Unavailable)?;
            if client.has_directory() {
                directory = "unknown"
            }
            quota_source = client.quota_source();
            let policy = self
                .outbound
                .egress
                .egress(account)
                .await
                .map_err(|_| Error::Denied)?;
            let (client, active) = config
                .routed(&self.outbound.routes, client, &policy)
                .await?;
            proxy = active;
            let tokens = probe(
                &self.checks,
                config,
                &mut auth,
                &client,
                matches!(mode, Check::Refresh),
            )
            .await?;
            let (catalog, usage) = tokio::join!(client.directory(&tokens), client.quota(&tokens));
            if let Ok(names) = catalog {
                directory = "ok";
                models = Some(names)
            }
            quota = if client.personal() {
                Some(usage?)
            } else {
                usage.ok()
            };
            Ok(())
        }
        .await;
        let status = match result {
            Ok(()) => "healthy",
            Err(Error::Revoked) => "revoked",
            Err(Error::Limited) => "limited",
            Err(Error::Denied) => "denied",
            Err(Error::Invalid | Error::Unavailable) => "unavailable",
        };
        let checked_at = self
            .checks
            .complete_check(
                &auth,
                storage::pg::monitor::Sample {
                    origin: match mode {
                        Check::Scheduled => "scheduled",
                        Check::Probe => "manual",
                        Check::Refresh => "refresh",
                    },
                    status,
                    duration_ms: started.elapsed().as_millis().min(i32::MAX as u128) as i32,
                    proxy: proxy.as_deref(),
                    directory,
                    models: models.as_deref(),
                    quota_source,
                    quota: quota
                        .as_ref()
                        .and_then(|q| q.remaining.map(|v| (v, q.resets_at))),
                    native: quota.as_ref().map(|q| (q.unit, q.amount.as_str())),
                },
            )
            .await?;
        Ok(Health {
            status: status.into(),
            expires_at: auth.expires_at.to_rfc3339(),
            checked_at: Some(checked_at.to_rfc3339()),
        })
    }

    pub async fn maintain(self) {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! { _=self.shutdown.cancelled()=>break, _=tick.tick()=>{} }
            if let Ok(accounts) = self.checks.due_authorizations().await {
                let mut checks = tokio::task::JoinSet::new();
                for account in accounts {
                    if checks.len() >= 4 {
                        checks.join_next().await;
                    }
                    if self.shutdown.is_cancelled() {
                        break;
                    }
                    let runner = self.clone();
                    checks.spawn(async move {
                        let _ = runner.inspect(account, Check::Scheduled).await;
                    });
                }
                while checks.join_next().await.is_some() {}
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    provider: String,
    material: providers::DirectGrant,
}

/// The same account, session, revision and egress fences as an OAuth callback.
/// Validate the new material before replacing a functioning authorization.
pub async fn bind_direct(
    State(AccountBindings(bindings)): State<AccountBindings>,
    State(Catalog(catalog)): State<Catalog>,
    State(outbound): State<Outbound>,
    Admin(_): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(binding): Json<Binding>,
) -> Result<StatusCode> {
    let config = outbound.config.as_deref().ok_or(ErrorCode::NotFound)?;
    let provider = config
        .oauth
        .get(&binding.provider)
        .ok_or(ErrorCode::NotFound)?;
    let platform = provider.upstream().ok_or(ErrorCode::Unsatisfied)?;
    let account = id.try_into().map_err(|_| ErrorCode::Unsatisfied)?;
    if !catalog
        .accounts(Some(account))
        .await?
        .iter()
        .any(|a| a.enabled && a.direct && a.platform == platform)
    {
        return Err(ErrorCode::Unsatisfied);
    }
    let session = session_digest(&headers)?;
    let tokens = provider.material(binding.material)?;
    let policy = outbound.egress.egress(account).await?;
    config
        .routed(&outbound.routes, provider, &policy)
        .await?
        .0
        .check(&tokens)
        .await?;
    let sealed = config.seal(
        format!("{id}/{}", provider.namespace()).as_bytes(),
        serde_json::to_vec(&tokens).map_err(|_| ErrorCode::InvalidInput)?,
    )?;
    bindings
        .authorize_account(
            &session,
            platform,
            account,
            &binding.provider,
            &sealed,
            tokens.expires_at.ok_or(ErrorCode::InvalidInput)?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
