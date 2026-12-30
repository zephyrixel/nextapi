//! Resend's transactional email API. Store only the sealed envelope until
//! acknowledged. Reuse the challenge id for provider-side deduplication.
use crate::Services;
use serde::Deserialize;
use std::{collections::BTreeSet, time::Duration};
use storage::pg::accounts::Mail;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    endpoint: String,
    api_key: String,
    pub sender: String,
    #[serde(default)]
    pub registration_open: bool,
    #[serde(default)]
    pub confirm_login: bool,
    #[serde(default)]
    allowed_domains: BTreeSet<String>,
    #[serde(default)]
    blocked_domains: BTreeSet<String>,
    #[serde(default)]
    plus_domains: BTreeSet<String>,
    pub domain_limit: Option<u32>,
    pub default_group_id: Option<i64>,
}

pub struct Mailer {
    pub config: Config,
    client: reqwest::Client,
}

fn domain_ok(s: &str) -> bool {
    s.len() <= 253
        && s.contains('.')
        && s.split('.').all(|p| {
            (1..=63).contains(&p.len())
                && !p.starts_with('-')
                && !p.ends_with('-')
                && p.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

impl Mailer {
    pub fn new(config: Config, local: bool) -> Result<Self, &'static str> {
        if outbound::endpoint(&config.endpoint, local).is_none_or(|u| u.query().is_some())
            || config.sender.trim().is_empty()
            || config.sender.chars().any(char::is_control)
            || config.api_key.trim().is_empty()
            || config.domain_limit == Some(0)
            || config.default_group_id.is_some_and(|id| id < 1)
            || !config
                .allowed_domains
                .iter()
                .chain(&config.blocked_domains)
                .chain(&config.plus_domains)
                .all(|d| domain_ok(d))
        {
            return Err("invalid mail configuration");
        }
        Ok(Self {
            config,
            client: outbound::client(Duration::from_secs(8))
                .map_err(|_| "mail client unavailable")?,
        })
    }

    pub fn address(&self, raw: &str) -> Option<String> {
        if raw.len() > 96 {
            return None;
        }
        let folded = raw.to_ascii_lowercase();
        let (mut local, domain) = folded.split_once('@')?;
        if !domain_ok(domain)
            || local.len() > 64
            || !local
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".+-_".contains(&c))
        {
            return None;
        }
        if self.config.plus_domains.contains(domain)
            && let Some((base, _)) = local.split_once('+')
        {
            local = base;
        }
        if local.is_empty()
            || local.starts_with('.')
            || local.ends_with('.')
            || local.contains("..")
        {
            return None;
        }
        Some(format!("{local}@{domain}"))
    }

    pub fn allowed(&self, address: &str) -> bool {
        self.config.registration_open
            && address.split_once('@').is_some_and(|(_, d)| {
                !self.config.blocked_domains.contains(d)
                    && (self.config.allowed_domains.is_empty()
                        || self.config.allowed_domains.contains(d))
            })
    }

    async fn send(&self, app: &Services, mut mail: Mail) {
        let Some(config) = app.integrations() else {
            return;
        };
        let Ok(body) = config.open(&mail.digest, &mut mail.sealed) else {
            return;
        };
        let sent = self
            .client
            .post(&self.config.endpoint)
            .bearer_auth(&self.config.api_key)
            .header("Idempotency-Key", format!("verification/{}", mail.id))
            .header("Content-Type", "application/json")
            .body(body.to_vec())
            .send()
            .await;
        if sent.is_ok_and(|r| r.status().is_success()) {
            let _ = app.store.delivered_mail(mail.id, mail.attempts).await;
        }
    }
}

pub async fn deliver(app: Services) {
    let Some(_) = app.integrations().and_then(|i| i.email.as_ref()) else {
        return;
    };
    let mut poll = tokio::time::interval(Duration::from_secs(2));
    loop {
        tokio::select! {
            _=app.shutdown.cancelled()=>break,
            _=poll.tick()=> {
                if let Ok(jobs) = app.store.due_mail().await {
                    let mut workers = tokio::task::JoinSet::new();
                    for job in jobs {
                        let service = app.clone();
                        workers.spawn(async move {
                            if let Some(mailer)=service.integrations().and_then(|c|c.email.as_ref()) {
                                mailer.send(&service,job).await;
                            }
                        });
                    }
                    while workers.join_next().await.is_some() {}
                }
            }
        }
    }
}
