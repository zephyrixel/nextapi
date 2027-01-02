use crate::write::{AuthenticatedWrite, Failure};
use access::registration::Challenge;
use chrono::{DateTime, Utc};
use std::future::Future;

pub mod inbox;
pub mod reports;

pub const MAILBOX_REQUEST_LIMIT: i64 = 5;
pub const SMTP_PROBE_LIMIT: i64 = 3;

/// Inbox quota notices and daily reports share the database clock's UTC day.
pub fn day_start(now: DateTime<Utc>) -> DateTime<Utc> {
    now.date_naive().and_time(chrono::NaiveTime::MIN).and_utc()
}

pub struct Template {
    pub event: String,
    pub locale: String,
    pub title: String,
    pub body: String,
    pub revision: i64,
}

impl Template {
    fn title(event: &str, locale: &str) -> Result<&'static str, Failure> {
        Ok(match (event, locale) {
            ("register", "en") => "Verify your email",
            ("reset", "en") => "Reset your password",
            ("login", "en") => "Confirm your sign-in",
            ("register", "zh") => "验证注册邮箱",
            ("reset", "zh") => "重置登录密码",
            ("login", "zh") => "确认登录",
            _ => return Err(Failure::Invalid),
        })
    }

    pub fn defaults(event: &str, locale: &str) -> Result<Self, Failure> {
        let title = Self::title(event, locale)?;
        let minutes = Challenge::LIFETIME_MINUTES;
        let body = if locale == "zh" {
            format!(
                "{{origin}} 的验证码将在 {minutes} 分钟后失效。如非本人操作，请忽略此邮件。\n\n{{code}}"
            )
        } else {
            format!(
                "Your code for {{origin}} expires in {minutes} minutes. If you did not request it, ignore this message.\n\n{{code}}"
            )
        };
        Ok(Self {
            event: event.into(),
            locale: locale.into(),
            title: title.into(),
            body,
            revision: 0,
        })
    }

    pub fn validate(&self) -> Result<(), Failure> {
        Self::title(&self.event, &self.locale)?;
        validate_template(&self.title, &self.body)
    }

    pub fn render(&self, origin: &str, code: &str) -> Result<String, Failure> {
        render_template(&self.title, &self.body, origin, code)
    }
}

fn validate_template(title: &str, body: &str) -> Result<(), Failure> {
    if title.trim().is_empty()
        || title.len() > 160
        || title.contains(['{', '}'])
        || title.chars().any(char::is_control)
        || body.len() > 4096
        || body.matches("{code}").count() != 1
        || body.chars().any(|c| c != '\n' && c.is_control())
        || body
            .replace("{code}", "")
            .replace("{origin}", "")
            .contains(['{', '}'])
    {
        return Err(Failure::Invalid);
    }
    Ok(())
}

fn render_template(title: &str, body: &str, origin: &str, code: &str) -> Result<String, Failure> {
    validate_template(title, body)?;
    Ok(body.replace("{origin}", origin).replace("{code}", code))
}

pub fn preview(
    event: &str,
    locale: &str,
    title: &str,
    body: &str,
    origin: &str,
) -> Result<(Template, String), Failure> {
    Ok((
        Template::defaults(event, locale)?,
        render_template(title, body, origin, "••••••")?,
    ))
}

pub trait Templates: Clone + Send + Sync + 'static {
    fn template(
        &self,
        event: &str,
        locale: &str,
    ) -> impl Future<Output = Result<Option<Template>, Failure>> + Send;
    fn set_template(
        &self,
        write: AuthenticatedWrite,
        template: Template,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    fn restore_template(
        &self,
        write: AuthenticatedWrite,
        event: &str,
        locale: &str,
        revision: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub async fn template(
    store: &impl Templates,
    event: &str,
    locale: &str,
) -> Result<Template, Failure> {
    Template::title(event, locale)?;
    match store.template(event, locale).await? {
        Some(template) => Ok(template),
        None => Template::defaults(event, locale),
    }
}

pub fn challenge_template(kind: Challenge) -> &'static str {
    match kind {
        Challenge::Bind { .. } | Challenge::Notify { .. } => "register",
        _ => kind.name(),
    }
}

pub struct Mailbox {
    pub id: i64,
    pub address: String,
    pub enabled: bool,
    pub verified_at: Option<chrono::DateTime<chrono::Utc>>,
    pub unsubscribed: bool,
}
pub struct Organization {
    pub organization: String,
    pub attributes: serde_json::Value,
    pub synced_at: chrono::DateTime<chrono::Utc>,
}
pub trait Presence: Clone + Send + Sync + 'static {
    fn organizations(
        &self,
        user: i64,
        session: Vec<u8>,
    ) -> impl Future<Output = Result<(Vec<Organization>, bool), Failure>> + Send;
    fn mailboxes(&self, user: i64) -> impl Future<Output = Result<Vec<Mailbox>, Failure>> + Send;
    fn change_mailbox(
        &self,
        user: i64,
        id: i64,
        enabled: Option<bool>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
pub enum Verification {
    Confirm(String),
    Request,
}
impl Verification {
    pub fn prepare(
        policy: &crate::registration::email::Policy,
        raw: &str,
        code: Option<String>,
    ) -> Result<(String, Self), Failure> {
        // Notification preferences treat excluded domains like malformed addresses.
        let address = policy.binding(raw).map_err(|_| Failure::Invalid)?;
        Ok((address, code.map(Self::Confirm).unwrap_or(Self::Request)))
    }
}

pub struct ChallengeMail {
    pub id: i64,
    pub digest: Vec<u8>,
    pub sealed: Vec<u8>,
    pub attempts: i32,
}

impl ChallengeMail {
    /// Index by the number of attempts already made, before the atomic claim.
    pub fn retry_seconds() -> [i32; 5] {
        std::array::from_fn(|attempt| 15 << attempt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mailbox_uses_binding_domains_with_the_notification_error_contract() {
        let mut policy = crate::registration::email::Policy::default();
        policy.domains.plus.insert("synthetic.invalid".into());
        let raw = "Fixture+Test@Synthetic.Invalid";
        let (address, action) = Verification::prepare(&policy, raw, None).unwrap();
        assert_eq!(address, "fixture@synthetic.invalid");
        assert!(matches!(action, Verification::Request));
        let (_, action) = Verification::prepare(&policy, raw, Some("synthetic".into())).unwrap();
        assert!(matches!(action, Verification::Confirm(_)));
        policy.domains.blocked.insert("synthetic.invalid".into());
        assert_eq!(policy.binding(raw), Err(Failure::Forbidden));
        assert!(matches!(
            Verification::prepare(&policy, raw, None),
            Err(Failure::Invalid)
        ));
    }

    #[test]
    fn template_requires_one_known_challenge_slot() {
        for event in ["login", "register", "reset"] {
            for lang in ["zh", "en"] {
                let Ok(mut t) = Template::defaults(event, lang) else {
                    panic!("missing default template")
                };
                assert!(t.render("site", "").is_ok());
                for invalid in ["{code} {other}", "{code}{code}", "{{code}}", "{origin}"] {
                    t.body = invalid.into();
                    assert!(t.render("site", "").is_err())
                }
            }
        }
    }
}
