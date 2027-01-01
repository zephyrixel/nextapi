use super::super::{
    error::{Error, ErrorEnvelope},
    session::Admin,
    write,
};
use application::notifications::{self, ProbeFailure, Template, Templates};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing,
};
use serde::{Deserialize, Serialize};
use std::future::Future;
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

pub fn language(headers: &HeaderMap) -> &'static str {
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

impl From<Template> for MailTemplate {
    fn from(template: Template) -> Self {
        Self {
            event: template.event,
            locale: template.locale,
            title: template.title,
            body: template.body,
            revision: template.revision.to_string(),
        }
    }
}

fn view(template: MailTemplate, origin: &str) -> Result<TemplateView, Error> {
    let defaults = Template::defaults(&template.event, &template.locale)?;
    let preview =
        notifications::render_template(&template.title, &template.body, origin, "••••••")?;
    Ok(TemplateView {
        template,
        defaults: defaults.into(),
        preview,
    })
}
#[utoipa::path(get,path="/api/v2/admin/templates/{event}/{locale}",operation_id="mailTemplate", tag = "templates",params(("event"=String,Path),("locale"=String,Path)),
 responses((status=200,body=TemplateView),(status="default",body=ErrorEnvelope)))]
pub async fn get<S: Templates>(
    State((mail_templates, site_origin)): State<(S, String)>,
    Admin(_): Admin,
    Path((event, locale)): Path<(String, String)>,
) -> Result<Json<TemplateView>, Error> {
    let template = notifications::template(&mail_templates, &event, &locale).await?;
    Ok(Json(view(template.into(), &site_origin)?))
}
#[utoipa::path(post,path="/api/v2/admin/templates/preview",operation_id="previewTemplate", tag = "templates",request_body=MailTemplate,
 responses((status=200,body=TemplateView),(status="default",body=ErrorEnvelope)))]
pub async fn preview(
    State(site_origin): State<String>,
    Admin(_): Admin,
    Json(template): Json<MailTemplate>,
) -> Result<Json<TemplateView>, Error> {
    Ok(Json(view(template, &site_origin)?))
}
#[utoipa::path(put,path="/api/v2/admin/templates",operation_id="saveTemplate", tag = "templates",params(("Idempotency-Key"=String,Header)),request_body=MailTemplate,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn save<S: Templates>(
    State(templates): State<S>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<MailTemplate>,
) -> Result<StatusCode, Error> {
    let cmd = write::authenticated(&actor, &headers, None, &body)?;
    Template::defaults(&body.event, &body.locale)?;
    notifications::validate_template(&body.title, &body.body)?;
    let template = Template {
        event: body.event,
        locale: body.locale,
        title: body.title,
        body: body.body,
        revision: parse_revision(&body.revision)?,
    };
    templates.set_template(cmd, template).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/v2/admin/templates/{event}/{locale}/restore",operation_id="restoreTemplate", tag = "templates",
 params(("event"=String,Path),("locale"=String,Path),("Idempotency-Key"=String,Header)),request_body=RestoreTemplate,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn restore<S: Templates>(
    State(templates): State<S>,
    Admin(actor): Admin,
    Path((event, locale)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<RestoreTemplate>,
) -> Result<StatusCode, Error> {
    Template::defaults(&event, &locale)?;
    let expected = parse_revision(&body.revision)?;
    let cmd = write::authenticated(
        &actor,
        &headers,
        None,
        &(event.as_str(), locale.as_str(), expected),
    )?;
    templates
        .restore_template(cmd, &event, &locale, expected)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn parse_revision(revision: &str) -> Result<i64, Error> {
    revision
        .parse::<i64>()
        .ok()
        .filter(|rev| *rev >= 0)
        .ok_or(Error::InvalidInput)
}

pub fn routes<S: Templates>(templates: S, origin: String) -> Router {
    Router::new()
        .route(
            "/admin/templates/{event}/{locale}",
            routing::get(get::<S>).with_state((templates.clone(), origin.clone())),
        )
        .route(
            "/admin/templates",
            routing::put(save::<S>).with_state(templates.clone()),
        )
        .route(
            "/admin/templates/preview",
            routing::post(preview).with_state(origin),
        )
        .route(
            "/admin/templates/{event}/{locale}/restore",
            routing::post(restore::<S>).with_state(templates),
        )
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MailProbe {
    deliver: bool,
}

#[utoipa::path(post,path="/api/v2/admin/mail/probe",operation_id="testSubmission", tag = "templates",request_body=MailProbe,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn probe<F, Fut>(
    State(submit): State<F>,
    Admin(actor): Admin,
    Json(body): Json<MailProbe>,
) -> Result<StatusCode, Error>
where
    F: Fn(i64, bool) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<(), ProbeFailure>> + Send + 'static,
{
    submit(actor.id, body.deliver)
        .await
        .map_err(|error| match error {
            ProbeFailure::InvalidConfiguration => Error::InvalidInput,
            ProbeFailure::MissingSubmission => Error::Unsatisfied,
            ProbeFailure::Upstream => Error::Upstream,
            ProbeFailure::Operation(failure) => Error::from(failure),
        })?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn probe_route<F, Fut>(submit: F) -> Router
where
    F: Fn(i64, bool) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<(), ProbeFailure>> + Send + 'static,
{
    Router::new().route(
        "/admin/mail/probe",
        routing::post(probe::<F, Fut>).with_state(submit),
    )
}
