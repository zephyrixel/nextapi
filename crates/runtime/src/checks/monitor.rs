use crate::{Error, error::oauth, upstream::Connections};
use application::resources::PolicyChange;
use pool::resources::{
    checks::{self, ProxyOption, Report},
    proxies::{self, Selection, Target},
};
use std::sync::Arc;
type Result<T> = std::result::Result<T, Error>;

#[derive(Clone)]
pub struct ProxyPolicy {
    pub config: Option<Arc<Connections>>,
    pub routes: storage::ProxyRoutes,
}

impl ProxyPolicy {
    pub(super) fn supports(&self, name: &str) -> bool {
        crate::routing::ModelRoutes::supports_in(self.config().map(|c| c.oauth.as_ref()), name)
    }

    pub(super) fn config(&self) -> Option<&Connections> {
        self.config.as_deref()
    }

    pub(super) fn configured(&self) -> Result<&Connections> {
        self.config().ok_or(Error::Denied)
    }

    pub(super) fn groups(&self, transport: &str, fallback: Option<&str>) -> Result<&[i64]> {
        let proxies = &self.configured()?.proxies;
        proxies::groups(transport, fallback, |name| {
            proxies.get(name).map(|p| p.policy.groups.as_slice())
        })
        .ok_or(Error::Invalid)
    }

    async fn allowed_groups(&self, name: &str) -> Result<&[i64]> {
        let config = self.configured()?;
        let target = self.routes.target(name).await?;
        let groups = self.groups(target.transport(), None)?;
        config.active_proxy(&target, groups).map_err(oauth)?;
        Ok(groups)
    }

    pub(super) async fn check(&self, name: &str, groups: &[i64]) -> Result<()> {
        self.configured()?
            .active_proxy(&self.routes.target(name).await?, groups)
            .map_err(oauth)?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct Monitor {
    pub reports: storage::PgAccountReports,
    pub inventory: storage::PgResourceInventory,
    pub connections: Option<Arc<Connections>>,
}

impl Monitor {
    pub async fn report(self, account: core_types::AccountId) -> Result<Report> {
        let (plan, samples) = self.reports.monitor(account).await?;
        let mut proxies = Vec::new();
        if let Some(config) = &self.connections {
            let routes = self
                .inventory
                .proxy_routes()
                .await?
                .into_iter()
                .map(Target::Route);
            let transports = config.proxies.keys().map(|name| Target::Transport(name));
            for target in routes.chain(transports) {
                let Ok(active) = config.active_proxy(&target, &plan.groups) else {
                    continue;
                };
                let (name, expires_at) = match &target {
                    Target::Route(route) => (
                        route.name.as_str(),
                        route
                            .expires_at
                            .and_then(|t| chrono::DateTime::from_timestamp_micros(t.as_micros())),
                    ),
                    Target::Transport(name) => (*name, config.proxies[*name].policy.expires_at),
                };
                proxies.push(ProxyOption {
                    name: name.into(),
                    active: active.into(),
                    expires_at,
                });
            }
        }
        Ok(Report {
            plan,
            samples,
            proxies,
        })
    }
}

#[derive(Clone)]
pub struct Scheduling {
    pub proxies: ProxyPolicy,
    pub governance: storage::PgGovernance,
    pub inventory: storage::PgResourceInventory,
    pub results: storage::PgOperationResults,
}

impl Scheduling {
    pub async fn apply(self, mut change: PolicyChange) -> Result<()> {
        let connections = self.proxies.configured()?;
        if !checks::valid_policy(change.accounts.len(), change.seconds) {
            return Err(Error::Invalid);
        }
        change.proxy = match proxies::selection(change.proxy) {
            Selection::Automatic => {
                if self
                    .results
                    .replay_account_policy(&change.write)
                    .await?
                    .is_some()
                {
                    return Ok(());
                }
                let groups = self.inventory.proxy_groups(&change.accounts).await?;
                let now = chrono::Utc::now();
                let names: Vec<_> = connections
                    .proxies
                    .iter()
                    .filter(|(_, proxy)| proxy.policy.available(now, &groups))
                    .map(|(name, _)| name.clone())
                    .collect();
                Some(
                    proxies::fastest(self.inventory.proxy_quality(&names).await?)
                        .ok_or(Error::Denied)?,
                )
            }
            Selection::Named(name) => Some(name),
            Selection::None => None,
        };
        let allowed = match change.proxy.as_deref() {
            Some(name) => self.proxies.allowed_groups(name).await?,
            None => &[],
        };
        Ok(self.governance.set_policy(change, allowed).await?)
    }
}
