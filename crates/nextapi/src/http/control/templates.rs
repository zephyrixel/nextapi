use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use serde::{Deserialize, Serialize};
use storage::pg::accounts::Template;
use utoipa::ToSchema;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MailTemplate {
    event: String,
    locale: String,
    title: String,
    body: String,
    revision: String,
}

#[derive(Serialize, ToSchema)]
pub struct TemplateView {
    template: MailTemplate,
    defaults: MailTemplate,
    preview: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreTemplate {
    revision: String,
}

pub(super) fn language(headers: &HeaderMap) -> &'static str {
    if headers
        .get("accept-language")
        .and_then(|s| s.to_str().ok())
        .and_then(|s| s.split([',', ';', '-']).next())
        .is_some_and(|v| v.eq_ignore_ascii_case("zh"))
    {
        "zh"
    } else {
        "en"
    }
}

fn defaults(event: &str, locale: &str) -> Result<MailTemplate> {
    let title = match (event, locale) {
        ("register", "en") => "Verify your email",
        ("reset", "en") => "Reset your password",
        ("login", "en") => "Confirm your sign-in",
        ("register", "zh") => "验证注册邮箱",
        ("reset", "zh") => "重置登录密码",
        ("login", "zh") => "确认登录",
        _ => return Err(ErrorCode::InvalidInput),
    };
    let body = if locale == "zh" {
        "{origin} 的验证码将在 10 分钟后失效。如非本人操作，请忽略此邮件。\n\n{code}"
    } else {
        "Your code for {origin} expires in 10 minutes. If you did not request it, ignore this message.\n\n{code}"
    };
    Ok(MailTemplate {
        event: event.into(),
        locale: locale.into(),
        title: title.into(),
        body: body.into(),
        revision: "0".into(),
    })
}

impl MailTemplate {
    fn render(&self, origin: &str, code: &str) -> Result<String> {
        if self.title.trim().is_empty()
            || self.title.len() > 160
            || self.title.contains(['{', '}'])
            || self.title.chars().any(char::is_control)
            || self.body.len() > 4096
            || self.body.matches("{code}").count() != 1
            || self.body.chars().any(|c| c != '\n' && c.is_control())
            || self
                .body
                .replace("{code}", "")
                .replace("{origin}", "")
                .contains(['{', '}'])
        {
            return Err(ErrorCode::InvalidInput);
        }
        Ok(self
            .body
            .replace("{origin}", origin)
            .replace("{code}", code))
    }
}
async fn load(
    mail_templates: &storage::PgMailTemplates,
    event: &str,
    locale: &str,
) -> Result<MailTemplate> {
    let default = defaults(event, locale)?;
    let Some(t) = mail_templates.template(event, locale).await? else {
        return Ok(default);
    };
    Ok(MailTemplate {
        event: t.event,
        locale: t.locale,
        title: t.title,
        body: t.body,
        revision: t.revision.to_string(),
    })
}
pub(super) async fn render(
    mail_templates: &storage::PgMailTemplates,
    site_origin: &str,
    event: &str,
    locale: &str,
    code: &str,
) -> Result<(String, String)> {
    let t = load(mail_templates, event, locale).await?;
    let text = t.render(site_origin, code)?;
    Ok((t.title, text))
}
#[utoipa::path(get,path="/api/v2/admin/templates/{event}/{locale}",operation_id="mailTemplate",params(("event"=String,Path),("locale"=String,Path)),
 responses((status=200,body=TemplateView),(status="default",body=ErrorEnvelope)))]
pub async fn get(
    State(mail_templates): State<storage::PgMailTemplates>,
    State(site_origin): State<String>,
    Admin(_): Admin,
    Path((event, locale)): Path<(String, String)>,
) -> Result<Json<TemplateView>> {
    let template = load(&mail_templates, &event, &locale).await?;
    let defaults = defaults(&event, &locale)?;
    let preview = template.render(&site_origin, "••••••")?;
    Ok(Json(TemplateView {
        template,
        defaults,
        preview,
    }))
}
#[utoipa::path(post,path="/api/v2/admin/templates/preview",operation_id="previewTemplate",request_body=MailTemplate,
 responses((status=200,body=TemplateView),(status="default",body=ErrorEnvelope)))]
pub async fn preview(
    State(site_origin): State<String>,
    Admin(_): Admin,
    Json(template): Json<MailTemplate>,
) -> Result<Json<TemplateView>> {
    let defaults = defaults(&template.event, &template.locale)?;
    let preview = template.render(&site_origin, "••••••")?;
    Ok(Json(TemplateView {
        template,
        defaults,
        preview,
    }))
}
#[utoipa::path(put,path="/api/v2/admin/templates",operation_id="saveTemplate",params(("Idempotency-Key"=String,Header)),request_body=MailTemplate,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn save(
    State(templates): State<storage::PgMailTemplates>,
    State(origin): State<String>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<MailTemplate>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &headers, "save_template", None, &body)?;
    defaults(&body.event, &body.locale)?;
    body.render(&origin, "")?;
    templates
        .set_template(
            cmd,
            Template {
                event: body.event,
                locale: body.locale,
                title: body.title,
                body: body.body,
                revision: body
                    .revision
                    .parse::<i64>()
                    .ok()
                    .filter(|v| *v >= 0)
                    .ok_or(ErrorCode::InvalidInput)?,
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/v2/admin/templates/{event}/{locale}/restore",operation_id="restoreTemplate",
 params(("event"=String,Path),("locale"=String,Path),("Idempotency-Key"=String,Header)),request_body=RestoreTemplate,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn restore(
    State(templates): State<storage::PgMailTemplates>,
    Admin(actor): Admin,
    Path((event, locale)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<RestoreTemplate>,
) -> Result<StatusCode> {
    defaults(&event, &locale)?;
    let expected = body
        .revision
        .parse::<i64>()
        .ok()
        .filter(|revision| *revision >= 0)
        .ok_or(ErrorCode::InvalidInput)?;
    let cmd = command(
        &actor,
        &headers,
        "restore_template",
        None,
        &(event.as_str(), locale.as_str(), expected),
    )?;
    templates
        .restore_template(cmd, &event, &locale, expected)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn template_requires_one_known_challenge_slot() {
        for event in ["login", "register", "reset"] {
            for lang in ["zh", "en"] {
                let Ok(mut t) = defaults(event, lang) else {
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

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MailProbe {
    deliver: bool,
}

#[utoipa::path(post,path="/api/v2/admin/mail/probe",operation_id="testSubmission",request_body=MailProbe,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn probe(
    State(integrations): State<crate::integrations::Configured>,
    State(waiting): State<std::sync::Arc<storage::RedisWaitRoom>>,
    Admin(actor): Admin,
    Json(body): Json<MailProbe>,
) -> Result<StatusCode> {
    waiting.throttle_subject("smtp_probe", actor.id, 3).await?;
    let smtp = integrations
        .as_ref()
        .and_then(|cfg| cfg.email.as_ref())
        .and_then(|mailer| mailer.config.smtp.as_ref())
        .ok_or(ErrorCode::Unsatisfied)?;
    smtp.probe(body.deliver).await?;
    Ok(StatusCode::NO_CONTENT)
}
