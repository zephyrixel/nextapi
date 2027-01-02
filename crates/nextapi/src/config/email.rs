//! Decode the flat deployment input once. Delivery clients do not carry registration policy.
use access::registration::Domains;
use runtime::mail::{Transactional, challenge};
use serde::Deserialize;
use std::{collections::BTreeSet, sync::Arc, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    smtp: Option<runtime::mail::Submission>,
    registration_terms: Option<String>,
    #[serde(default)]
    require_invitation: bool,
    turnstile: Option<challenge::Turnstile>,
    captcha: Option<challenge::Cloud>,
    endpoint: String,
    api_key: String,
    sender: String,
    #[serde(default)]
    registration_open: bool,
    #[serde(default)]
    confirm_login: bool,
    #[serde(default)]
    allowed_domains: BTreeSet<String>,
    #[serde(default)]
    blocked_domains: BTreeSet<String>,
    #[serde(default)]
    plus_domains: BTreeSet<String>,
    domain_limit: Option<u32>,
    default_group_id: Option<i64>,
}

pub struct Configured {
    pub policy: Arc<application::registration::email::Policy>,
    pub challenge: Arc<challenge::Signup>,
    pub registration_terms: Option<String>,
    pub smtp: Option<Arc<runtime::mail::Submission>>,
    pub delivery: Arc<Transactional>,
}

impl Input {
    pub fn load(self, local: bool) -> Result<Configured, &'static str> {
        let config = self;
        if !config
            .registration_terms
            .as_deref()
            .is_none_or(application::site::valid_terms)
        {
            return Err("invalid mail configuration");
        }
        let policy = application::registration::email::Policy {
            domains: Domains {
                allowed: config.allowed_domains,
                blocked: config.blocked_domains,
                plus: config.plus_domains,
                limit: config.domain_limit,
            },
            registration_open: config.registration_open,
            require_invitation: config.require_invitation,
            terms_revision: config
                .registration_terms
                .as_deref()
                .map(super::publication::revision),
            default_group: config.default_group_id,
            confirm_login: config.confirm_login,
            requires_challenge: config.turnstile.is_some() || config.captcha.is_some(),
        };
        if !policy.valid() {
            return Err("invalid mail configuration");
        }
        let client =
            outbound::client(Duration::from_secs(8)).map_err(|_| "mail client unavailable")?;
        let challenge =
            challenge::Signup::new(client.clone(), config.turnstile, config.captcha, local)?;
        Ok(Configured {
            policy: Arc::new(policy),
            challenge: Arc::new(challenge),
            registration_terms: config.registration_terms,
            smtp: config.smtp.map(Arc::new),
            delivery: Arc::new(Transactional::new(
                client,
                config.endpoint,
                config.api_key,
                config.sender,
                local,
            )?),
        })
    }
}
