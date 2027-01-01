use crate::{Error, upstream::Upstream};
use providers::oauth::Provider;
use storage::{PgAccountBindings, PgAccountEgress, ProxyRoutes};

pub struct Authorization<'a> {
    pub bindings: &'a PgAccountBindings,
    pub egress: &'a PgAccountEgress,
    pub proxies: &'a ProxyRoutes,
}

pub(crate) struct AccountCallback<'a> {
    pub name: &'a str,
    pub account: i64,
    pub session: &'a [u8],
    pub code: &'a str,
    pub state: &'a str,
    pub verifier: &'a str,
}

impl Authorization<'_> {
    pub(crate) async fn finish(
        &self,
        upstream: &Upstream,
        provider: &Provider,
        callback: AccountCallback<'_>,
    ) -> Result<(), Error> {
        let AccountCallback {
            name,
            account,
            session,
            code,
            state,
            verifier,
        } = callback;
        let (provider, _) = upstream
            .routed(
                self.proxies,
                provider,
                &self.egress.egress(account.try_into()?).await?,
            )
            .await?;
        let platform = provider.upstream().ok_or(Error::Forbidden)?;
        let tokens = provider.exchange(code, state, verifier).await?;
        let context = format!("{account}/{}", provider.namespace());
        let sealed = upstream.seal(
            context.as_bytes(),
            serde_json::to_vec(&tokens).map_err(|_| Error::Unavailable)?,
        )?;
        self.bindings
            .authorize_account(
                session,
                platform,
                account.try_into()?,
                name,
                &sealed,
                tokens.expires_at.ok_or(Error::InvalidInput)?,
            )
            .await?;
        Ok(())
    }
}

use chrono::{Duration, Utc};
use core_types::AccountId;
use providers::oauth::Error as OAuthError;
use std::sync::Arc;
use storage::{
    PgAccountChecks,
    pg::oauth::{Authorization as Credential, Status},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

#[derive(Clone)]
pub struct Checks {
    pub upstream: Option<Arc<Upstream>>,
    pub egress: PgAccountEgress,
    pub routes: ProxyRoutes,
    pub checks: PgAccountChecks,
    pub shutdown: CancellationToken,
    pub tasks: TaskTracker,
}

pub enum Check {
    Probe,
    Refresh,
    Scheduled,
}

async fn probe(
    checks: &storage::PgAccountChecks,
    config: &Upstream,
    auth: &mut Credential,
    provider: &providers::oauth::Provider,
    force: bool,
) -> Result<providers::oauth::Tokens, OAuthError> {
    let context = format!("{}/{}", auth.account_id, provider.namespace());
    let mut tokens = config.tokens(auth.account_id, provider, std::mem::take(&mut auth.sealed))?;
    if provider.direct() {
        if auth.expires_at <= Utc::now() + Duration::seconds(30) {
            return Err(OAuthError::Revoked);
        }
        provider.check(&tokens).await?;
        return Ok(tokens);
    }
    if !force && auth.expires_at > Utc::now() + Duration::minutes(2) {
        match provider.check(&tokens).await {
            Err(OAuthError::Revoked) => {}
            result => return result.map(|_| tokens),
        }
    }
    tokens = provider.refresh(&tokens).await?;
    auth.sealed = config.seal(
        context.as_bytes(),
        serde_json::to_vec(&tokens).map_err(|_| OAuthError::Invalid)?,
    )?;
    auth.expires_at = tokens.expires_at.ok_or(OAuthError::Invalid)?;
    checks
        .save_rotation(auth)
        .await
        .map_err(|_| OAuthError::Unavailable)?;
    provider.check(&tokens).await?;
    Ok(tokens)
}

impl Checks {
    pub fn spawn(
        &self,
        account: AccountId,
        mode: Check,
    ) -> tokio::task::JoinHandle<Result<Status, Error>> {
        let runner = self.clone();
        self.tasks
            .spawn(async move { runner.inspect(account, mode).await })
    }

    pub async fn supervise(&self, id: i64, mode: Check) -> Result<Status, Error> {
        self.spawn(id.try_into().map_err(|_| Error::Conflict)?, mode)
            .await
            .map_err(|_| Error::Unavailable)?
    }

    async fn inspect(&self, account: AccountId, mode: Check) -> Result<Status, Error> {
        let config = self.upstream.as_deref().ok_or(Error::NotFound)?;
        if self.shutdown.is_cancelled() {
            return Err(Error::Unavailable);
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
            let client = config
                .oauth
                .get(&auth.provider)
                .ok_or(OAuthError::Unavailable)?;
            if client.has_directory() {
                directory = "unknown"
            }
            quota_source = client.quota_source();
            let policy = self
                .egress
                .egress(account)
                .await
                .map_err(|_| OAuthError::Denied)?;
            let (client, active) = config.routed(&self.routes, client, &policy).await?;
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
            Err(OAuthError::Revoked) => "revoked",
            Err(OAuthError::Limited) => "limited",
            Err(OAuthError::Denied) => "denied",
            Err(OAuthError::Invalid | OAuthError::Unavailable) => "unavailable",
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
        Ok(Status {
            health: status.into(),
            expires_at: auth.expires_at,
            checked_at: Some(checked_at),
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
