//! Process configuration. Secrets never enter control DTOs or database settings.
use api::http::boundary::ProtocolPolicy;
use base64::{Engine, engine::general_purpose::STANDARD};
use providers::{adaptation::Limits, oauth};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, sync::Arc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    client_adaptation: Limits,
    openai_bridge: Option<pool::resources::proxies::Bridge>,
    protocol: Option<ProtocolPolicy>,
    #[serde(default)]
    detectors: BTreeMap<String, providers::moderation::DetectorConfig>,
    #[serde(default)]
    publication: super::publication::PublicationInput,
    origin: String,
    compliance_notice: Option<String>,
    trusted_proxy: Option<std::net::IpAddr>,
    #[serde(default)]
    exempt_admin_control: bool,
    #[serde(default)]
    proxies: BTreeMap<String, ProxyConfig>,
    sealing_key: String,
    email: Option<super::email::Input>,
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

/// Loaded once and consumed by the composition root. Route groups only receive
/// their own policies, public projections or clients.
pub struct Integration {
    pub transport: runtime::upstream::Transport,
    pub credentials: Arc<runtime::credentials::InferenceCredentials>,
    pub protocol: Option<ProtocolPolicy>,
    pub screening: Arc<runtime::moderation::Settings>,
    pub publication: Arc<application::site::Publication>,
    pub federation: Arc<runtime::identity::Federation>,
    pub options: Arc<api::http::federation::options::Configured>,
    pub compliance_notice: Option<String>,
    pub trusted_proxy: Option<std::net::IpAddr>,
    pub exempt_admin_control: bool,
    pub email: Option<super::email::Configured>,
    pub rails: Arc<[payments::Rail]>,
}

pub(super) fn load() -> Result<Integration, &'static str> {
    let path =
        std::env::var_os("NEXTAPI_INTEGRATIONS").ok_or("integration configuration missing")?;
    let data = fs::read(path).map_err(|_| "integration configuration unreadable")?;
    let file: File =
        serde_json::from_slice(&data).map_err(|_| "invalid integration configuration")?;
    if file
        .compliance_notice
        .as_ref()
        .is_some_and(|n| n.trim().is_empty() || n.len() > 16384)
    {
        return Err("invalid compliance notice");
    }
    let (publication, external_groups) = file.publication.load()?;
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
        let url = outbound::proxy_endpoint(&spec.url, local).ok_or("invalid proxy")?;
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
                pool::resources::proxies::Transport {
                    groups: spec.groups,
                    expires_at: spec.expires_at,
                    fallback: spec.fallback,
                },
            ),
        );
    }
    pool::resources::proxies::validate(
        proxies
            .iter()
            .map(|(name, proxy)| (name.as_str(), &proxy.policy)),
        file.openai_bridge.as_ref(),
    )?;
    if let Some(policy) = &file.protocol {
        policy.validate()?;
    }
    let oauth = oauth::configure(
        file.oauth,
        &file.origin,
        local,
        &file.client_adaptation,
        &profiles,
        api::http::federation::callback_url,
    )?;
    let rails = payments::configure(file.payments, &file.origin, local)?;
    let sealing = Arc::new(runtime::sealing::Sealer::new(&key)?);
    let connections = Arc::new(runtime::upstream::Connections::new(
        proxies,
        Arc::new(oauth),
    ));
    let inference_credentials = Arc::new(runtime::credentials::InferenceCredentials::new(
        &key,
        connections.clone(),
        sealing.clone(),
        file.openai_bridge,
    ));
    let screening = Arc::new(runtime::moderation::Settings {
        sealing: sealing.clone(),
        detectors: file
            .detectors
            .into_iter()
            .map(|(name, config)| Ok((name, providers::moderation::Detector::new(config, local)?)))
            .collect::<Result<_, &str>>()?,
    });
    let email = file.email.map(|input| input.load(local)).transpose()?;
    let federation = Arc::new(runtime::identity::Federation {
        connections: connections.clone(),
        sealing: sealing.clone(),
        policy: application::registration::ExternalPolicy {
            admin_only: publication.admin_only,
            terms_revision: publication.revision(),
            external_group: external_groups.registration,
            first_binding_group: external_groups.first_binding,
            email_registration_restricted: email
                .as_ref()
                .is_some_and(|mail| mail.policy.restricts_external()),
        },
        origin: file.origin,
    });
    let options = public_options(&federation, email.as_ref(), &rails);
    Ok(Integration {
        transport: runtime::upstream::Transport {
            connections,
            sealing,
        },
        credentials: inference_credentials,
        screening,
        protocol: file.protocol,
        publication: Arc::new(publication),
        federation,
        options: Arc::new(options),
        email,
        compliance_notice: file.compliance_notice,
        trusted_proxy: file.trusted_proxy.map(|ip| ip.to_canonical()),
        exempt_admin_control: file.exempt_admin_control,
        rails,
    })
}

fn public_options(
    federation: &runtime::identity::Federation,
    mail: Option<&super::email::Configured>,
    rails: &[payments::Rail],
) -> api::http::federation::options::Configured {
    use api::http::federation::options::{Configured, LoginOption, Signup};
    let signup = mail
        .filter(|mail| {
            application::site::registration_open(
                federation.policy.admin_only,
                mail.policy.registration_open,
            )
        })
        .map(|mail| Signup {
            invitation_required: mail.policy.require_invitation,
            terms: mail.registration_terms.clone(),
            terms_revision: mail.policy.terms_revision.clone(),
            turnstile_site_key: mail.challenge.site_key(),
            captcha: mail.challenge.presentation(),
        });
    let providers = federation
        .connections
        .oauth
        .iter()
        .filter_map(|(name, provider)| {
            let registration = federation.policy.login_option(
                provider.direct(),
                provider.upstream().is_some(),
                provider.registration(),
                provider.social(),
            )?;
            Some(LoginOption {
                setup_only: provider.setup_only(),
                name: name.clone(),
                platform: provider.upstream().map(str::to_owned),
                registration,
            })
        })
        .collect();
    Configured {
        signup,
        email_recovery: mail.is_some(),
        providers,
        products: commerce::products::Catalog::from_rails(rails).into(),
    }
}
