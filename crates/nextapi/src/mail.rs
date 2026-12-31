//! Resend's transactional email API. Store only the sealed envelope until
//! acknowledged. Reuse the challenge id for provider-side deduplication.
pub mod challenge;

use crate::Services;
use serde::Deserialize;
use std::{collections::BTreeSet, time::Duration};
use storage::pg::accounts::Mail;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub smtp: Option<Submission>,
    pub registration_terms: Option<String>,
    #[serde(default)]
    pub require_invitation: bool,
    pub turnstile: Option<Turnstile>,
    captcha: Option<challenge::Cloud>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turnstile {
    pub site_key: String,
    secret: String,
    verify_url: Option<String>,
}

pub struct Mailer {
    pub config: Config,
    pub captcha: Option<challenge::Verifier>,
    client: reqwest::Client,
}

pub(crate) fn domain_ok(s: &str) -> bool {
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
    pub fn new(mut config: Config, local: bool) -> Result<Self, &'static str> {
        if config
            .registration_terms
            .as_ref()
            .is_some_and(|text| text.trim().is_empty() || text.len() > 32768)
            || (config.captcha.is_some() && (local || config.turnstile.is_some()))
            || config.turnstile.as_ref().is_some_and(|t| {
                (local && t.verify_url.is_none())
                    || t.site_key.trim().is_empty()
                    || t.secret.trim().is_empty()
                    || t.verify_url
                        .as_deref()
                        .is_some_and(|url| !local || outbound::endpoint(url, true).is_none())
            })
            || outbound::endpoint(&config.endpoint, local).is_none_or(|u| u.query().is_some())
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
        let client =
            outbound::client(Duration::from_secs(8)).map_err(|_| "mail client unavailable")?;
        let captcha = config
            .captcha
            .take()
            .map(|c| c.configure(&client))
            .transpose()?;
        Ok(Self {
            config,
            captcha,
            client,
        })
    }

    pub fn challenge_required(&self) -> bool {
        self.config.turnstile.is_some() || self.captcha.is_some()
    }

    pub fn terms_revision(&self) -> Option<String> {
        use sha2::{Digest, Sha256};
        self.config
            .registration_terms
            .as_deref()
            .map(|text| hex::encode(Sha256::digest(text)))
    }

    /// Siteverify consumes a token once. Only accept the registration action on our own host.
    pub async fn verify_signup(
        &self,
        origin: &str,
        ip: std::net::IpAddr,
        response: Option<&str>,
    ) -> bool {
        if let Some(captcha) = &self.captcha {
            let Some(proof) = response.filter(|s| !s.trim().is_empty() && s.len() <= 8192) else {
                return false;
            };
            return captcha.verify(proof, ip).await;
        }
        let Some(policy) = &self.config.turnstile else {
            return true;
        };
        let Some(token) = response.filter(|s| !s.is_empty() && s.len() <= 2048) else {
            return false;
        };
        let Ok(url) = reqwest::Url::parse(origin) else {
            return false;
        };
        let endpoint = policy
            .verify_url
            .as_deref()
            .unwrap_or("https://challenges.cloudflare.com/turnstile/v0/siteverify");
        let Ok(reply) = self
            .client
            .post(endpoint)
            .form(&[("secret", policy.secret.as_str()), ("response", token)])
            .send()
            .await
        else {
            return false;
        };
        if !reply.status().is_success() {
            return false;
        }
        #[derive(Deserialize)]
        struct Verification {
            success: bool,
            hostname: String,
            action: String,
        }
        reply.json::<Verification>().await.is_ok_and(|v| {
            v.success && v.action == "register" && Some(v.hostname.as_str()) == url.host_str()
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
        self.config.registration_open && self.accepts_domain(address)
    }
    pub fn accepts_domain(&self, address: &str) -> bool {
        address.split_once('@').is_some_and(|(_, d)| {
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
            let _ = app.accounts.delivered_mail(mail.id, mail.attempts).await;
        }
    }
}

async fn notify(app: &Services, n: storage::pg::presence::Notice) {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let Some(cfg) = app.integrations() else {
        return;
    };
    let Some(mailer) = &cfg.email else { return };
    let title = match n.kind.as_str() {
        "low_balance" => "余额不足",
        "subscription_ending" => "订阅即将到期",
        "quota_low" => "剩余额度较低",
        _ => return,
    };
    let Ok(proof) = serde_json::to_vec(&(n.destination, n.verified)) else {
        return;
    };
    let Ok(bytes) = cfg.seal(b"unsubscribe", proof) else {
        return;
    };
    let url = format!(
        "{}/api/v2/notifications/unsubscribe?proof={}",
        app.origin,
        URL_SAFE_NO_PAD.encode(bytes)
    );
    let sent = mailer
        .client
        .post(&mailer.config.endpoint)
        .bearer_auth(&mailer.config.api_key)
        .header(
            "Idempotency-Key",
            format!("notice/{}/{}", n.inbox_id, n.destination),
        )
        .json(
            &serde_json::json!({"from":mailer.config.sender,"to":[n.address],"subject":title,
         "text":format!("{title}。请登录查看详情。\n退订此邮箱的通知：{url}")}),
        )
        .send()
        .await;
    if sent.is_ok_and(|r| r.status().is_success()) {
        let _ = app.presence.complete_notification(&n).await;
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
                if let Ok(jobs) = app.accounts.due_mail().await {
                    let mut workers = tokio::task::JoinSet::new();
                    for job in jobs {
                        let service = app.clone();
                        workers.spawn(async move {
                            if let Some(mailer)=service.integrations().and_then(|c|c.email.as_ref()) {
                                mailer.send(&service,job).await;
                            }
                        });
                    }
                    if let Ok(notices)=app.presence.due_notifications().await{
                        for n in notices{
                            let service=app.clone();
                            workers.spawn(async move{notify(&service,n).await;});
                        }
                    }
                    while workers.join_next().await.is_some() {}
                }
            }
        }
    }
}

/// An administrator may probe only the operator-configured submission host
/// and mailbox. No user-supplied destination, relay address or message body.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    host: String,
    port: Option<std::num::NonZeroU16>,
    ca_certificate: Option<String>,
    username: String,
    password: String,
    from: String,
    recipient: String,
}

impl Submission {
    pub async fn probe(&self, deliver: bool) -> Result<(), crate::http::dto::ErrorCode> {
        use crate::http::dto::ErrorCode;
        use lettre::{
            AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
            transport::smtp::authentication::Credentials,
        };
        if !domain_ok(&self.host) || self.username.is_empty() || self.password.is_empty() {
            return Err(ErrorCode::InvalidInput);
        }
        let message = Message::builder()
            .from(self.from.parse().map_err(|_| ErrorCode::InvalidInput)?)
            .to(self
                .recipient
                .parse()
                .map_err(|_| ErrorCode::InvalidInput)?)
            .subject("NextAPI mail delivery check")
            .body("Mail submission succeeded.".to_owned())
            .map_err(|_| ErrorCode::InvalidInput)?;
        use lettre::transport::smtp::client::{Certificate, Tls, TlsParameters};
        let mut tls = TlsParameters::builder(self.host.clone());
        if let Some(pem) = &self.ca_certificate {
            let ca = Certificate::from_pem(pem.as_bytes()).map_err(|_| ErrorCode::InvalidInput)?;
            tls = tls.add_root_certificate(ca);
        }
        let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&self.host)
            .port(self.port.map_or(465, u16::from))
            .tls(Tls::Wrapper(
                tls.build().map_err(|_| ErrorCode::InvalidInput)?,
            ))
            .timeout(Some(Duration::from_secs(8)))
            .credentials(Credentials::new(
                self.username.clone(),
                self.password.clone(),
            ))
            .build();
        if deliver {
            transport
                .send(message)
                .await
                .map_err(|_| ErrorCode::Upstream)?;
        } else if !transport
            .test_connection()
            .await
            .map_err(|_| ErrorCode::Upstream)?
        {
            return Err(ErrorCode::Upstream);
        }
        Ok(())
    }
}

impl Mailer {
    pub async fn deliver_notices(&self, app: &Services) -> Result<(), storage::StorageError> {
        for _ in 0..10 {
            let Some(job) = app.operations.next_notice().await? else {
                break;
            };
            let ok = self
                .client
                .post(&self.config.endpoint)
                .bearer_auth(&self.config.api_key)
                .header("Idempotency-Key", format!("notice/{}", job.id))
                .json(
                    &serde_json::json!({"from":self.config.sender,"to":[job.recipient],
                    "subject":format!("NextAPI · {}",job.kind),"text":job.detail}),
                )
                .send()
                .await
                .is_ok_and(|reply| reply.status().is_success());
            app.operations.sent_notice(&job, ok).await?;
        }
        Ok(())
    }
}
