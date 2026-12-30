//! Closed settings, compiled once at deployment load. Login, discovery and
//! token refresh never acquire an inference identity.
use super::signing::Signing;
use crate::oauth::{Config, Error, Platform};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
pub enum Version {
    #[serde(rename = "v1")]
    OpenAi,
    #[serde(rename = "2023-06-01")]
    Messages,
    #[serde(rename = "v1beta")]
    Gemini,
}

impl Version {
    fn for_platform(platform: Platform) -> Option<Self> {
        match platform {
            Platform::Openai => Some(Self::OpenAi),
            Platform::Claude => Some(Self::Messages),
            Platform::Gemini => Some(Self::Gemini),
            _ => None,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub revision: u64,
    protocol_versions: Option<BTreeSet<Version>>,
    beta_policy: Option<BTreeSet<String>>,
    identities: Option<BTreeSet<Identity>>,
    tls_profiles: BTreeMap<String, outbound::TlsProfile>,
}

pub type Clients = BTreeMap<String, reqwest::Client>;

impl Limits {
    pub fn clients(&self, proxy: Option<url::Url>) -> Result<Clients, Error> {
        if self.tls_profiles.len() > 16
            || self.beta_policy.as_ref().is_some_and(|s| !valid_betas(s))
        {
            return Err(Error::Invalid);
        }
        self.tls_profiles
            .iter()
            .map(|(name, profile)| {
                if !token(name) {
                    return Err(Error::Invalid);
                }
                let client = profile
                    .client(Duration::from_secs(10), proxy.clone())
                    .ok_or(Error::Invalid)?;
                Ok((name.clone(), client))
            })
            .collect()
    }
}

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Identity {
    Codex,
    ClaudeCode,
    GeminiCli,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Fingerprint {
    Off,
    #[default]
    Device,
    Session,
    Full,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Inherit {
    Inherit,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Setting<T> {
    Inherit(Inherit),
    Set(T),
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mapping {
    #[default]
    Strict,
    Reversible,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Continuation {
    #[default]
    RequestOnly,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reasoning {
    #[default]
    SupportedOnly,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    protocol_version: Option<Setting<Version>>,
    beta_policy: Option<Setting<BTreeSet<String>>>,
    tool_mapping: Mapping,
    #[serde(rename = "continuation")]
    _continuation: Continuation,
    #[serde(rename = "reasoning_metadata")]
    _reasoning_metadata: Reasoning,
    identity: Option<Identity>,
    client_version: Option<String>,
    fingerprint: Option<Fingerprint>,
    normalize_dates: bool,
    pub(crate) tls_profile: Option<String>,
    pub(crate) signing: Option<Signing>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Restriction {
    beta_policy: Option<BTreeSet<String>>,
    operations: Option<BTreeSet<String>>,
}

#[derive(Clone)]
pub(super) struct Device {
    pub identity: Identity,
    pub version: String,
    pub mode: Fingerprint,
}

#[derive(Default)]
pub(crate) struct EffectivePolicy {
    pub(super) revision: u64,
    pub(super) version: Option<Version>,
    pub(super) betas: BTreeSet<String>,
    pub(super) reversible: bool,
    pub(super) device: Option<Device>,
    pub(super) normalize_dates: bool,
}

pub(super) fn token(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn valid_betas(values: &BTreeSet<String>) -> bool {
    values.len() <= 16 && values.iter().all(|v| token(v))
}

pub(crate) fn compile(config: &mut Config, limits: &Limits) -> Result<(), Error> {
    let version = Version::for_platform(config.platform);
    let provider = config.adaptation.as_ref();
    let defaults = Settings::default();
    let p = provider.unwrap_or(&defaults);
    if version.is_none()
        && (provider.is_some() || config.models.values().any(|m| m.adaptation.is_some()))
        || matches!(p.protocol_version,Some(Setting::Set(v)) if Some(v) != version)
        || p.beta_policy.is_some() && config.anthropic_beta.is_some()
        || p.normalize_dates && config.platform != Platform::Claude
        || p.fingerprint.is_some() && p.identity != Some(Identity::Codex)
        || p.client_version.is_some() != p.identity.is_some()
        || p.tls_profile
            .as_ref()
            .is_some_and(|key| !limits.tls_profiles.contains_key(key))
    {
        return Err(Error::Invalid);
    }
    if let (Some(legacy), Some(allowed)) = (&config.anthropic_beta, &limits.beta_policy)
        && legacy.split(',').any(|v| !allowed.contains(v.trim()))
    {
        return Err(Error::Invalid);
    }
    let device = if let Some(identity) = p.identity {
        let client = p.client_version.as_deref().ok_or(Error::Invalid)?;
        if !matches!(
            (identity, config.platform),
            (Identity::Codex, Platform::Openai)
                | (Identity::ClaudeCode, Platform::Claude)
                | (Identity::GeminiCli, Platform::Gemini)
        ) || limits
            .identities
            .as_ref()
            .is_some_and(|set| !set.contains(&identity))
            || !token(client)
            || !client.starts_with(|c: char| c.is_ascii_digit())
        {
            return Err(Error::Invalid);
        }
        Some(Device {
            identity,
            version: client.to_owned(),
            mode: p.fingerprint.unwrap_or_default(),
        })
    } else {
        None
    };
    let betas = match &p.beta_policy {
        Some(Setting::Set(values))
            if config.platform != Platform::Gemini && valid_betas(values) =>
        {
            values.clone()
        }
        Some(Setting::Set(_)) => return Err(Error::Invalid),
        _ => BTreeSet::new(),
    };
    if limits
        .beta_policy
        .as_ref()
        .is_some_and(|allowed| !betas.is_subset(allowed))
    {
        return Err(Error::Invalid);
    }
    for model in config.models.values_mut() {
        let restriction = model.adaptation.as_ref();
        let selected = restriction
            .and_then(|r| r.beta_policy.as_ref())
            .unwrap_or(&betas);
        if !selected.is_subset(&betas)
            || config.anthropic_beta.is_some()
                && restriction.is_some_and(|r| r.beta_policy.is_some())
            || version.is_some_and(|v| {
                limits
                    .protocol_versions
                    .as_ref()
                    .is_some_and(|s| !s.contains(&v))
            })
        {
            return Err(Error::Invalid);
        }
        if let Some(ops) = restriction.and_then(|r| r.operations.as_ref()) {
            if ops.is_empty() || ops.iter().any(|op| !model.supports(config.platform, op)) {
                return Err(Error::Invalid);
            }
            model.operations = Some(ops.clone());
        }
        model.policy = Arc::new(EffectivePolicy {
            revision: limits.revision,
            version,
            betas: selected.clone(),
            reversible: matches!(p.tool_mapping, Mapping::Reversible),
            device: device.clone(),
            normalize_dates: p.normalize_dates,
        });
    }
    Ok(())
}
