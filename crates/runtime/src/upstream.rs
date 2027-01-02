use pool::resources::proxies::{self, Egress, EgressError, Target};
use providers::{
    adaptation::Clients,
    oauth::{self, Provider},
};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bridge {
    pub transport: String,
    pub percent: u8,
}

pub struct Proxy {
    profiles: Clients,
    client: reqwest::Client,
    pub policy: proxies::Transport,
}

impl Proxy {
    pub fn new(profiles: Clients, client: reqwest::Client, policy: proxies::Transport) -> Self {
        Self {
            profiles,
            client,
            policy,
        }
    }
}

#[derive(Clone)]
pub struct Transport {
    pub connections: Arc<Connections>,
    pub sealing: Arc<crate::sealing::Sealer>,
}

pub struct Connections {
    pub proxies: BTreeMap<String, Proxy>,
    pub oauth: Arc<BTreeMap<String, Provider>>,
}

impl Connections {
    pub fn new(proxies: BTreeMap<String, Proxy>, oauth: Arc<BTreeMap<String, Provider>>) -> Self {
        Self { proxies, oauth }
    }

    pub(crate) fn active_proxy<'a>(
        &'a self,
        target: &'a Target<'_>,
        groups: &[i64],
    ) -> Result<&'a str, oauth::Error> {
        target
            .resolve(chrono::Utc::now(), groups, |name| {
                self.proxies.get(name).map(|p| &p.policy)
            })
            .map_err(|error| match error {
                EgressError::Denied => oauth::Error::Denied,
                EgressError::Unavailable => oauth::Error::Unavailable,
            })
    }

    pub async fn routed(
        &self,
        routes: &storage::ProxyRoutes,
        provider: &Provider,
        egress: &Egress,
    ) -> Result<(Provider, Option<String>), oauth::Error> {
        let Some(name) = egress.proxy.as_deref() else {
            return Ok((provider.clone(), None));
        };
        let target = routes
            .target(name)
            .await
            .map_err(|_| oauth::Error::Unavailable)?;
        let active = self.active_proxy(&target, &egress.groups)?;
        let proxy = self.proxies.get(active).ok_or(oauth::Error::Unavailable)?;
        Ok((
            provider.with_egress(proxy.client.clone(), &proxy.profiles)?,
            Some(active.into()),
        ))
    }
}
