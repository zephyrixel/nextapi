use crate::{Error, sealing::Sealer, upstream::Connections};
use providers::oauth::Provider;
use storage::{PgAccountBindings, PgAccountEgress, ProxyRoutes};

#[derive(Clone)]
pub struct Authorization {
    pub bindings: PgAccountBindings,
    pub egress: PgAccountEgress,
    pub proxies: ProxyRoutes,
}

pub(crate) struct AccountCallback<'a> {
    pub name: &'a str,
    pub account: i64,
    pub session: &'a [u8],
    pub code: &'a str,
    pub state: &'a str,
    pub verifier: &'a str,
}

impl Authorization {
    pub(crate) async fn finish(
        &self,
        connections: &Connections,
        sealing: &Sealer,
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
        let (provider, _) = connections
            .routed(
                &self.proxies,
                provider,
                &self.egress.egress(account.try_into()?).await?,
            )
            .await
            .map_err(crate::error::oauth)?;
        let platform = provider.upstream().ok_or(Error::Forbidden)?;
        let tokens = provider
            .exchange(code, state, verifier)
            .await
            .map_err(crate::error::oauth)?;
        let sealed = seal_account(sealing, account, &provider, &tokens)?;
        self.bindings
            .authorize_account(
                session,
                platform,
                account.try_into()?,
                name,
                &sealed,
                tokens.expires_at.ok_or(Error::Invalid)?,
            )
            .await?;
        Ok(())
    }
}

use application::resources::checks::{Credential, Observation};
use chrono::Utc;
use core_types::AccountId;
use pool::resources::checks::{self as policy, Health, Probe, Status};
use providers::oauth::Error as OAuthError;
use storage::PgAccountChecks;
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use crate::upstream::Transport;

#[derive(Clone)]
pub struct Checks {
    pub clients: Option<Transport>,
    pub egress: PgAccountEgress,
    pub routes: ProxyRoutes,
    pub checks: PgAccountChecks,
    pub shutdown: CancellationToken,
    pub tasks: TaskTracker,
}

use pool::resources::checks::Mode as Check;

async fn probe(
    checks: &storage::PgAccountChecks,
    sealing: &Sealer,
    auth: &mut Credential,
    provider: &providers::oauth::Provider,
    mode: Check,
) -> Result<providers::oauth::Tokens, OAuthError> {
    let context = format!("{}/{}", auth.account_id, provider.namespace());
    let mut tokens = sealing.tokens(auth.account_id, provider, std::mem::take(&mut auth.sealed))?;
    let remaining = (auth.expires_at - Utc::now()).num_milliseconds();
    match policy::probe(mode, provider.direct(), remaining) {
        Probe::Expired => return Err(OAuthError::Revoked),
        Probe::Direct => {
            provider.check(&tokens).await?;
            return Ok(tokens);
        }
        Probe::CheckThenRotateIfRevoked => match provider.check(&tokens).await {
            Err(OAuthError::Revoked) => {}
            result => return result.map(|_| tokens),
        },
        Probe::Rotate => {}
    }
    tokens = provider.refresh(&tokens).await?;
    auth.sealed = sealing.seal(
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
    fn spawn(
        &self,
        account: AccountId,
        mode: Check,
    ) -> tokio::task::JoinHandle<Result<Status, Error>> {
        let runner = self.clone();
        self.tasks
            .spawn(async move { runner.inspect(account, mode).await })
    }

    pub async fn supervise(self, (id, mode): (i64, Check)) -> Result<Status, Error> {
        self.spawn(id.try_into().map_err(|_| Error::Conflict)?, mode)
            .await
            .map_err(|_| Error::Unavailable)?
    }

    async fn inspect(&self, account: AccountId, mode: Check) -> Result<Status, Error> {
        let config = self.clients.as_ref().ok_or(Error::Missing)?;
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
                .connections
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
            let (client, active) = config
                .connections
                .routed(&self.routes, client, &policy)
                .await?;
            proxy = active;
            let tokens = probe(&self.checks, &config.sealing, &mut auth, &client, mode).await?;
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
        let health = match result {
            Ok(()) => Health::Healthy,
            Err(OAuthError::Revoked) => Health::Revoked,
            Err(OAuthError::Limited) => Health::Limited,
            Err(OAuthError::Denied) => Health::Denied,
            Err(OAuthError::Invalid | OAuthError::Unavailable) => Health::Unavailable,
        };
        let checked_at = self
            .checks
            .complete_check(
                &auth,
                health,
                Observation {
                    origin: mode.origin(),
                    status: health.name(),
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
            health: health.name().into(),
            expires_at: auth.expires_at,
            checked_at: Some(checked_at),
        })
    }

    pub async fn maintain(self) {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _ = self.shutdown.cancelled() => break,
                _ = tick.tick() => {}
            }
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

pub mod resets;

use application::resources::{BatchResults, Direct};
impl Checks {
    pub async fn refresh(self, ids: Vec<AccountId>) -> Result<BatchResults, Error> {
        if !policy::valid_batch(&ids) {
            return Err(Error::Invalid);
        }
        let mut results = Vec::with_capacity(ids.len());
        for group in ids.chunks(4) {
            let checks: Vec<_> = group
                .iter()
                .map(|&account| (account, self.spawn(account, Check::Refresh)))
                .collect();
            for (account, check) in checks {
                results.push((account, check.await.map_err(|_| Error::Unavailable)?));
            }
        }
        Ok(results)
    }
}

#[derive(Clone)]
pub struct DirectBinding {
    pub clients: Option<Transport>,
    pub authorization: Authorization,
    pub catalog: storage::PgCatalog,
}
impl DirectBinding {
    pub async fn bind(self, binding: Direct) -> Result<(), Error> {
        use application::catalog::Read as _;
        let id = binding.id;
        let config = self.clients.as_ref().ok_or(Error::Missing)?;
        let provider = config
            .connections
            .oauth
            .get(&binding.provider)
            .ok_or(Error::Missing)?;
        let platform = provider.upstream().ok_or(Error::Denied)?;
        let account = id.try_into().map_err(|_| Error::Denied)?;
        if !self
            .catalog
            .accounts(Some(account))
            .await?
            .iter()
            .any(|a| policy::can_bind_direct(a.enabled, a.direct, a.platform == platform))
        {
            return Err(Error::Denied);
        }
        let session = binding.session;
        let tokens = provider
            .material(serde_json::from_value(binding.material).map_err(|_| Error::Invalid)?)
            .map_err(crate::error::oauth)?;
        let policy = self.authorization.egress.egress(account).await?;
        config
            .connections
            .routed(&self.authorization.proxies, provider, &policy)
            .await
            .map_err(crate::error::oauth)?
            .0
            .check(&tokens)
            .await
            .map_err(crate::error::oauth)?;
        let sealed = seal_account(&config.sealing, id, provider, &tokens)?;
        self.authorization
            .bindings
            .authorize_account(
                &session,
                platform,
                account,
                &binding.provider,
                &sealed,
                tokens.expires_at.ok_or(Error::Invalid)?,
            )
            .await?;
        Ok(())
    }
}

pub mod connectors;
pub mod monitor;
pub mod transfer;

fn seal_account(
    sealing: &Sealer,
    account: i64,
    provider: &Provider,
    material: &providers::oauth::Tokens,
) -> Result<Vec<u8>, Error> {
    let context = format!("{account}/{}", provider.namespace());
    Ok(sealing.seal(
        context.as_bytes(),
        serde_json::to_vec(material).map_err(|_| Error::Unavailable)?,
    )?)
}
