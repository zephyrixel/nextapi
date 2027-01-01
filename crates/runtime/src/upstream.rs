use providers::{
    adaptation::{AttemptFacts, Clients},
    oauth::{self, Provider},
};
use rand::{Rng, rngs::OsRng};
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    hmac,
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
    pub fn allows(&self, groups: &[i64]) -> bool {
        !groups.is_empty() && groups.iter().all(|g| self.groups.contains(g))
    }
    fn active(&self) -> bool {
        self.expires_at.is_none_or(|t| t > chrono::Utc::now())
    }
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

pub struct Upstream {
    pub proxies: BTreeMap<String, Proxy>,
    pub oauth: Arc<BTreeMap<String, Provider>>,
    openai_bridge: Option<Bridge>,
    seal: LessSafeKey,
    namespaces: hmac::Key,
}

impl Upstream {
    pub fn new(
        key: &[u8],
        openai_bridge: Option<Bridge>,
        proxies: BTreeMap<String, Proxy>,
        oauth: Arc<BTreeMap<String, Provider>>,
    ) -> Result<Self, &'static str> {
        let seal = LessSafeKey::new(
            UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| "invalid sealing key")?,
        );
        let derived = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, key),
            b"nextapi/client-adaptation",
        );
        let namespaces = hmac::Key::new(hmac::HMAC_SHA256, derived.as_ref());
        Ok(Self {
            proxies,
            oauth,
            openai_bridge,
            seal,
            namespaces,
        })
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
        route: &'a storage::pg::proxies::Route,
        groups: &[i64],
    ) -> Result<(&'a str, &'a Proxy), oauth::Error> {
        self.select_proxy(
            &route.transport,
            groups,
            Some((route.expires_at, route.fallback.as_deref())),
        )
    }

    fn select_proxy<'a>(
        &'a self,
        name: &'a str,
        groups: &[i64],
        route: Option<(Option<chrono::DateTime<chrono::Utc>>, Option<&'a str>)>,
    ) -> Result<(&'a str, &'a Proxy), oauth::Error> {
        let primary = self
            .proxies
            .get(name)
            .filter(|p| p.allows(groups))
            .ok_or(oauth::Error::Denied)?;
        let (expires, fallback) = route.unwrap_or((None, primary.fallback.as_deref()));
        if primary.active() && expires.is_none_or(|at| at > chrono::Utc::now()) {
            return Ok((name, primary));
        }
        let fallback = fallback.ok_or(oauth::Error::Unavailable)?;
        let backup = self
            .proxies
            .get(fallback)
            .filter(|p| p.active() && p.allows(groups))
            .ok_or(oauth::Error::Unavailable)?;
        Ok((fallback, backup))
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
    pub async fn credentials(
        &self,
        access: &storage::PgInferenceAccess,
        routes: &storage::ProxyRoutes,
        plan: &gateway::chat::Plan,
        account: core_types::AccountId,
        provider: &str,
    ) -> Result<(Provider, oauth::Tokens, AttemptFacts), oauth::Error> {
        let client = self.oauth.get(provider).ok_or(oauth::Error::Unavailable)?;
        let generation = plan.authorization(account).ok_or(oauth::Error::Denied)?;
        let (root, sealed, mut egress, headers) = access
            .inference_material(account, plan, generation, provider)
            .await
            .map_err(|_| oauth::Error::Unavailable)?;
        // Explicit account routes take precedence. All shadows of a physical
        // OAuth account stay in the same cohort, including after a refresh.
        if egress.proxy.is_none()
            && client.upstream() == Some("openai")
            && !client.direct()
            && let Some(bridge) = &self.openai_bridge
            && root.rem_euclid(100) < i64::from(bridge.percent)
        {
            egress.proxy = Some(bridge.transport.clone());
        }
        let tokens = self.tokens(root, client, sealed)?;
        if tokens.expires_at.is_none_or(|at| at <= chrono::Utc::now()) {
            return Err(oauth::Error::Denied);
        }
        // Fixed-width components prevent ambiguous concatenations. The physical
        // authorization owner and the selected local account are both bound.
        let i = plan.invocation();
        let route = plan.route();
        let mut scope = hmac::Context::with_key(&self.namespaces);
        for component in [
            i.user.get(),
            i.grant.get(),
            i.revision,
            i.group.get(),
            route.route_id.get(),
            route.revision,
            account.get(),
            root,
            generation,
        ] {
            scope.update(&component.to_be_bytes());
        }
        scope.update(provider.as_bytes());
        let scope = scope
            .sign()
            .as_ref()
            .try_into()
            .map_err(|_| oauth::Error::Invalid)?;
        Ok((
            self.routed(routes, client, &egress)
                .await?
                .0
                .with_overrides(&headers, account.get(), plan.invocation().id.get())?,
            tokens,
            AttemptFacts { call: i.id, scope },
        ))
    }

    pub fn tokens(
        &self,
        account: i64,
        provider: &Provider,
        mut sealed: Vec<u8>,
    ) -> Result<oauth::Tokens, oauth::Error> {
        let context = format!("{account}/{}", provider.namespace());
        serde_json::from_slice(self.open(context.as_bytes(), &mut sealed)?)
            .map_err(|_| oauth::Error::Invalid)
    }
    pub fn seal_artifact(&self, id: i64, data: Vec<u8>) -> Result<Vec<u8>, oauth::Error> {
        self.seal(format!("media/{id}").as_bytes(), data)
    }

    pub fn open_artifact<'a>(&self, id: i64, data: &'a mut [u8]) -> Result<&'a [u8], oauth::Error> {
        self.open(format!("media/{id}").as_bytes(), data)
    }

    pub fn seal(&self, context: &[u8], mut data: Vec<u8>) -> Result<Vec<u8>, oauth::Error> {
        let nonce = OsRng.r#gen::<[u8; 12]>();
        self.seal
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(context),
                &mut data,
            )
            .map_err(|_| oauth::Error::Unavailable)?;
        data.extend_from_slice(&nonce);
        Ok(data)
    }
    pub fn open<'a>(&self, context: &[u8], data: &'a mut [u8]) -> Result<&'a [u8], oauth::Error> {
        let (body, nonce) =
            data.split_at_mut(data.len().checked_sub(12).ok_or(oauth::Error::Invalid)?);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| oauth::Error::Invalid)?;
        self.seal
            .open_in_place(nonce, Aad::from(context), body)
            .map(|plain| &*plain)
            .map_err(|_| oauth::Error::Invalid)
    }
}
