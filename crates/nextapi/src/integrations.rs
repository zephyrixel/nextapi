//! Process configuration. Secrets never enter control DTOs or database settings.
use base64::{Engine, engine::general_purpose::STANDARD};
use providers::{
    adaptation::Limits,
    oauth::{self, Provider},
};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, sync::Arc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    client_adaptation: Limits,
    openai_bridge: Option<runtime::upstream::Bridge>,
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
struct ProxyConfig {
    url: String,
    groups: Vec<i64>,
    expires_at: Option<chrono::DateTime<chrono::Utc>>,
    fallback: Option<String>,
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
    pub upstream: Arc<runtime::upstream::Upstream>,
    pub protocol: Option<ProtocolPolicy>,
    pub screening: Arc<runtime::moderation::Settings>,
    pub publication: crate::http::control::publication::Publication,
    pub origin: String,
    pub compliance_notice: Option<String>,
    pub trusted_proxy: Option<std::net::IpAddr>,
    pub exempt_admin_control: bool,
    pub email: Option<crate::mail::Mailer>,
    pub rails: std::sync::Arc<[payments::Rail]>,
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
                runtime::upstream::Proxy::new(
                    profiles,
                    client,
                    spec.groups,
                    spec.expires_at,
                    spec.fallback,
                ),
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
        let upstream = Arc::new(runtime::upstream::Upstream::new(
            &key,
            file.openai_bridge,
            proxies,
            Arc::new(oauth),
        )?);
        let screening = Arc::new(runtime::moderation::Settings {
            upstream: upstream.clone(),
            detectors: file
                .detectors
                .into_iter()
                .map(|(name, config)| Ok((name, crate::moderation::Detector::new(config, local)?)))
                .collect::<Result<_, &str>>()?,
        });
        Ok(Self {
            upstream,
            screening,
            protocol: file.protocol,
            publication: file.publication,
            email: file
                .email
                .map(|c| crate::mail::Mailer::new(c, local))
                .transpose()?,
            origin: file.origin,
            compliance_notice: file.compliance_notice,
            trusted_proxy: file.trusted_proxy.map(|ip| ip.to_canonical()),
            exempt_admin_control: file.exempt_admin_control,
            rails: rails.into(),
        })
    }
}
