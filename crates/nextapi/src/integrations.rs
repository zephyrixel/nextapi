//! Process configuration. Secrets never enter control DTOs or database settings.
use base64::{Engine, engine::general_purpose::STANDARD};
use providers::{
    adaptation::{AttemptFacts, Clients, Limits},
    oauth::{self, Provider},
};
use rand::{Rng, rngs::OsRng};
use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::hmac;
use serde::Deserialize;
use std::{collections::BTreeMap, fs, sync::Arc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    client_adaptation: Limits,
    openai_bridge: Option<Bridge>,
    protocol: Option<ProtocolPolicy>,
    #[serde(default)]
    detectors: BTreeMap<String, crate::moderation::DetectorConfig>,
    #[serde(default)]
    publication: crate::http::control::publication::Publication,
    origin: String,
    compliance_notice: Option<String>,
    trusted_proxy: Option<std::net::IpAddr>,
    #[serde(default)]
    exempt_admin_control: bool,
    #[serde(default)]
    proxies: BTreeMap<String, ProxyConfig>,
    sealing_key: String,
    email: Option<crate::mail::Config>,
    #[serde(default)]
    oauth: BTreeMap<String, oauth::Config>,
    #[serde(default)]
    payments: Vec<payments::Config>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bridge {
    transport: String,
    percent: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProxyConfig {
    url: String,
    groups: Vec<i64>,
    expires_at: Option<chrono::DateTime<chrono::Utc>>,
    fallback: Option<String>,
}

pub struct Proxy {
    profiles: Clients,
    client: reqwest::Client,
    pub groups: Vec<i64>,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
    pub fallback: Option<String>,
}

impl Proxy {
    fn allows(&self, groups: &[i64]) -> bool {
        !groups.is_empty() && groups.iter().all(|g| self.groups.contains(g))
    }
    fn active(&self) -> bool {
        self.expires_at.is_none_or(|t| t > chrono::Utc::now())
    }
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolPolicy {
    pub minimum: semver::Version,
    pub maximum: semver::Version,
    pub recommended: semver::Version,
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub required: bool,
}
pub(crate) type Configured = Option<std::sync::Arc<Integrations>>;

pub struct Integrations {
    openai_bridge: Option<Bridge>,
    pub protocol: Option<ProtocolPolicy>,
    pub detectors: BTreeMap<String, crate::moderation::Detector>,
    pub publication: crate::http::control::publication::Publication,
    pub proxies: BTreeMap<String, Proxy>,
    pub origin: String,
    pub compliance_notice: Option<String>,
    pub trusted_proxy: Option<std::net::IpAddr>,
    pub exempt_admin_control: bool,
    pub oauth: Arc<BTreeMap<String, Provider>>,
    pub email: Option<crate::mail::Mailer>,
    pub rails: std::sync::Arc<[payments::Rail]>,
    seal: LessSafeKey,
    namespaces: hmac::Key,
}

impl Integrations {
    pub fn load() -> Result<Self, &'static str> {
        let path =
            std::env::var_os("NEXTAPI_INTEGRATIONS").ok_or("integration configuration missing")?;
        let data = fs::read(path).map_err(|_| "integration configuration unreadable")?;
        let mut file: File =
            serde_json::from_slice(&data).map_err(|_| "invalid integration configuration")?;
        if file
            .compliance_notice
            .as_ref()
            .is_some_and(|n| n.trim().is_empty() || n.len() > 16384)
        {
            return Err("invalid compliance notice");
        }
        if !file.publication.prepare() {
            return Err("invalid public content");
        }
        let local = file.origin.starts_with("http://");
        let origin = outbound::browser_url(&file.origin, local).ok_or("invalid public origin")?;
        if origin.origin().ascii_serialization() != file.origin {
            return Err("expected a canonical origin");
        }
        let key = STANDARD
            .decode(file.sealing_key)
            .map_err(|_| "invalid sealing key")?;
        let seal = LessSafeKey::new(
            UnboundKey::new(&aead::AES_256_GCM, &key).map_err(|_| "invalid sealing key")?,
        );
        let derived = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, &key),
            b"nextapi/client-adaptation",
        );
        let namespaces = hmac::Key::new(hmac::HMAC_SHA256, derived.as_ref());
        let profiles = file
            .client_adaptation
            .clients(None)
            .map_err(|_| "invalid client adaptation")?;
        let mut proxies = BTreeMap::new();
        for (name, spec) in file.proxies {
            let url = oauth::endpoint(&spec.url, local).map_err(|_| "invalid proxy")?;
            if name.is_empty()
                || name.len() > 40
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                || spec.groups.is_empty()
                || url.path() != "/"
                || url.query().is_some()
            {
                return Err("invalid proxy");
            }
            let profiles = file
                .client_adaptation
                .clients(Some(url.clone()))
                .map_err(|_| "invalid client transport")?;
            let client = outbound::proxied(std::time::Duration::from_secs(10), url)
                .map_err(|_| "invalid proxy")?;
            proxies.insert(
                name,
                Proxy {
                    profiles,
                    client,
                    groups: spec.groups,
                    expires_at: spec.expires_at,
                    fallback: spec.fallback,
                },
            );
        }
        if file
            .openai_bridge
            .as_ref()
            .is_some_and(|b| b.percent > 100 || !proxies.contains_key(&b.transport))
        {
            return Err("invalid OpenAI bridge");
        }
        for (name, proxy) in &proxies {
            if let Some(other) = &proxy.fallback
                && (other == name || !proxies.get(other).is_some_and(|p| p.allows(&proxy.groups)))
            {
                return Err("invalid proxy fallback");
            }
        }
        if let Some(p) = &file.protocol
            && (p.minimum.cmp_precedence(&p.recommended).is_gt()
                || p.recommended.cmp_precedence(&p.maximum).is_gt()
                || p.capabilities.iter().any(|v| {
                    !matches!(
                        v.as_str(),
                        "json" | "sse" | "ws" | "tools" | "history" | "images" | "embeddings"
                    )
                }))
        {
            return Err("invalid protocol policy");
        }
        let mut oauth = BTreeMap::new();
        let mut routes = std::collections::BTreeSet::new();
        for (name, config) in file.oauth {
            if !(1..=40).contains(&name.len())
                || !name
                    .bytes()
                    .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'-' | b'_'))
            {
                return Err("invalid provider name");
            }
            let callback = if config.callback_alias {
                format!("{}/api/v2/auth/callback/{name}", file.origin)
            } else {
                format!("{}/api/v2/oauth/{name}/callback", file.origin)
            };
            let provider =
                Provider::configured(config, callback, local, &file.client_adaptation, &profiles)
                    .map_err(|_| "invalid authorization provider")?;
            for alias in provider.models().keys() {
                if !routes.insert((provider.upstream(), alias.clone())) {
                    return Err("ambiguous inference model");
                }
            }
            oauth.insert(name, provider);
        }
        let mut rails = Vec::new();
        let mut revisions = std::collections::BTreeSet::new();
        let mut active = BTreeMap::new();
        for item in file.payments {
            let rail = payments::Rail::new(item, &file.origin, local)
                .map_err(|_| "invalid payment configuration")?;
            if !revisions.insert((rail.method, rail.instance.revision))
                || (rail.instance.accepts_new
                    && active
                        .insert(
                            (rail.method, rail.product.id.clone()),
                            rail.product_revision.clone(),
                        )
                        .is_some_and(|old| old != rail.product_revision))
            {
                return Err("ambiguous payment configuration");
            }
            rails.push(rail);
        }
        Ok(Self {
            openai_bridge: file.openai_bridge,
            protocol: file.protocol,
            publication: file.publication,
            detectors: file
                .detectors
                .into_iter()
                .map(|(name, c)| Ok((name, crate::moderation::Detector::new(c, local)?)))
                .collect::<Result<_, &str>>()?,
            email: file
                .email
                .map(|c| crate::mail::Mailer::new(c, local))
                .transpose()?,
            origin: file.origin,
            compliance_notice: file.compliance_notice,
            trusted_proxy: file.trusted_proxy.map(|ip| ip.to_canonical()),
            exempt_admin_control: file.exempt_admin_control,
            oauth: Arc::new(oauth),
            proxies,
            seal,
            namespaces,
            rails: rails.into(),
        })
    }
    pub fn proxy<'a>(
        &'a self,
        name: &'a str,
        groups: &[i64],
    ) -> Result<(&'a str, &'a Proxy), oauth::Error> {
        let proxy = self
            .proxies
            .get(name)
            .filter(|p| p.allows(groups))
            .ok_or(oauth::Error::Denied)?;
        if proxy.active() {
            return Ok((name, proxy));
        }
        let fallback = proxy.fallback.as_deref().ok_or(oauth::Error::Unavailable)?;
        let backup = self
            .proxies
            .get(fallback)
            .filter(|p| p.active() && p.allows(groups))
            .ok_or(oauth::Error::Unavailable)?;
        Ok((fallback, backup))
    }
    pub fn resolve_route<'a>(
        &'a self,
        r: &'a storage::pg::proxies::Route,
        groups: &[i64],
    ) -> Result<(&'a str, &'a Proxy), oauth::Error> {
        let primary = self
            .proxies
            .get(&r.transport)
            .filter(|p| p.allows(groups))
            .ok_or(oauth::Error::Denied)?;
        if primary.active() && r.expires_at.is_none_or(|v| v > chrono::Utc::now()) {
            return Ok((&r.transport, primary));
        }
        let other = r.fallback.as_deref().ok_or(oauth::Error::Unavailable)?;
        let proxy = self
            .proxies
            .get(other)
            .filter(|p| p.active() && p.allows(groups))
            .ok_or(oauth::Error::Unavailable)?;
        Ok((other, proxy))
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
