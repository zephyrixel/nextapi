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
    pub groups: Vec<i64>,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
    pub fallback: Option<String>,
}

impl Proxy {
    pub fn new(
        profiles: Clients,
        client: reqwest::Client,
        groups: Vec<i64>,
        expires_at: Option<chrono::DateTime<chrono::Utc>>,
        fallback: Option<String>,
    ) -> Self {
        Self {
            profiles,
            client,
            groups,
            expires_at,
            fallback,
        }
    }
}

pub struct Connections {
    pub proxies: BTreeMap<String, Proxy>,
    pub oauth: Arc<BTreeMap<String, Provider>>,
}

impl Connections {
    pub fn new(proxies: BTreeMap<String, Proxy>, oauth: Arc<BTreeMap<String, Provider>>) -> Self {
        Self { proxies, oauth }
    }

    pub fn proxy<'a>(
        &'a self,
        name: &'a str,
        groups: &[i64],
    ) -> Result<(&'a str, &'a Proxy), oauth::Error> {
        self.select_proxy(name, groups, None)
    }

    pub fn resolve_route<'a>(
        &'a self,
        route: &'a pool::resources::proxies::Route,
        groups: &[i64],
    ) -> Result<(&'a str, &'a Proxy), oauth::Error> {
        self.select_proxy(
            &route.transport,
            groups,
            Some((route.expires_at.map(core_types::InstantUtc::as_micros), route.fallback.as_deref())),
        )
    }

    fn select_proxy<'a>(
        &'a self,
        name: &'a str,
        groups: &[i64],
        route: Option<(Option<i64>, Option<&'a str>)>,
    ) -> Result<(&'a str, &'a Proxy), oauth::Error> {
        let now = chrono::Utc::now();
        pool::resources::route_egress(
            name,
            route.map(|(at, fallback)| (at.is_none_or(|at| at > now.timestamp_micros()), fallback)),
            groups,
            |name| {
                self.proxies.get(name).map(|proxy| pool::resources::Egress {
                    transport: proxy,
                    groups: &proxy.groups,
                    active: proxy.expires_at.is_none_or(|at| at > now),
                    fallback: proxy.fallback.as_deref(),
                })
            },
        )
        .map_err(|error| match error {
            pool::resources::EgressError::Denied => oauth::Error::Denied,
            pool::resources::EgressError::Unavailable => oauth::Error::Unavailable,
        })
    }
    pub async fn routed(
        &self,
        routes: &storage::ProxyRoutes,
        provider: &Provider,
        egress: &storage::pg::monitor::Egress,
    ) -> Result<(Provider, Option<String>), oauth::Error> {
        let Some(name) = egress.proxy.as_deref() else {
            return Ok((provider.clone(), None));
        };
        let route;
        let (active, proxy) = if name.starts_with('@') {
            route = routes
                .proxy_route(name)
                .await
                .map_err(|_| oauth::Error::Unavailable)?;
            self.resolve_route(&route, &egress.groups)?
        } else {
            self.proxy(name, &egress.groups)?
        };
        Ok((
            provider.with_egress(proxy.client.clone(), &proxy.profiles)?,
            Some(active.into()),
        ))
    }
}
