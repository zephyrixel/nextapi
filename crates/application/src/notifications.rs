pub const OPS_MAIL_LEASE_SECONDS: i32 = 120;
pub const SUBSCRIPTION_NOTICE_DAYS: i32 = 3;
pub const QUOTA_LOW_REMAINING: i32 = 10;

pub fn delivery_state(delivered: bool, attempts: i32) -> &'static str {
    if delivered {
        "sent"
    } else if attempts >= 5 {
        "failed"
    } else {
        "waiting"
    }
}

pub const PREVIOUS_DAY_REPORT: &str = "Previous UTC day, %s requests, %s errors";
pub const PEAK_LATENCY_REPORT: &str = "Peak latency %s ms";

use crate::write::{AuthenticatedWrite, Failure};
use std::future::Future;

pub struct Template {
    pub event: String,
    pub locale: String,
    pub title: String,
    pub body: String,
    pub revision: i64,
}

impl Template {
    pub fn defaults(event: &str, locale: &str) -> Result<Self, Failure> {
        let title = match (event, locale) {
            ("register", "en") => "Verify your email",
            ("reset", "en") => "Reset your password",
            ("login", "en") => "Confirm your sign-in",
            ("register", "zh") => "验证注册邮箱",
            ("reset", "zh") => "重置登录密码",
            ("login", "zh") => "确认登录",
            _ => return Err(Failure::Invalid),
        };
        let body = if locale == "zh" {
            "{origin} 的验证码将在 10 分钟后失效。如非本人操作，请忽略此邮件。\n\n{code}"
        } else {
            "Your code for {origin} expires in 10 minutes. If you did not request it, ignore this message.\n\n{code}"
        };
        Ok(Self {
            event: event.into(),
            locale: locale.into(),
            title: title.into(),
            body: body.into(),
            revision: 0,
        })
    }

    pub fn render(&self, origin: &str, code: &str) -> Result<String, Failure> {
        render_template(&self.title, &self.body, origin, code)
    }
}

pub fn validate_template(title: &str, body: &str) -> Result<(), Failure> {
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

pub fn render_template(
    title: &str,
    body: &str,
    origin: &str,
    code: &str,
) -> Result<String, Failure> {
    validate_template(title, body)?;
    Ok(body.replace("{origin}", origin).replace("{code}", code))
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
    let default = Template::defaults(event, locale)?;
    Ok(store.template(event, locale).await?.unwrap_or(default))
}

pub enum ProbeFailure {
    InvalidConfiguration,
    MissingSubmission,
    Upstream,
    Operation(Failure),
}

pub struct Notice {
    pub id: i64,
    pub call_id: i64,
    pub kind: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

pub trait Notices: Clone + Send + Sync + 'static {
    fn notices(
        &self,
        owner: core_types::UserId,
    ) -> impl Future<Output = Result<Vec<Notice>, Failure>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;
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
