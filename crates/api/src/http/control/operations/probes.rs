use crate::http::{
    error::{Error, ErrorEnvelope},
    session::Admin,
    write::{account_query, authenticated, existing, id, text},
};
use application::operations as ops;
use axum::{
    Json, Router,
    extract::{Query, State},
    http::HeaderMap,
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;
#[derive(Serialize, ToSchema)]
pub struct ProbeTemplate {
    id: String,
    name: String,
    seconds: i32,
    revision: String,
    references: Vec<String>,
}

impl From<ops::ProbeTemplate> for ProbeTemplate {
    fn from(row: ops::ProbeTemplate) -> Self {
        Self {
            id: row.id.to_string(),
            name: row.name,
            seconds: row.seconds,
            revision: row.revision.to_string(),
            references: row
                .references
                .into_iter()
                .map(|id| id.to_string())
                .collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ProbeEffect {
    id: String,
    revision: String,
    seconds: Option<i32>,
    eligible: bool,
}

impl From<ops::ProbeEffect> for ProbeEffect {
    fn from(row: ops::ProbeEffect) -> Self {
        Self {
            id: row.id.to_string(),
            revision: row.revision.to_string(),
            seconds: row.seconds,
            eligible: row.eligible,
        }
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProbeTarget {
    id: String,
    revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateEdit {
    id: Option<String>,
    revision: Option<String>,
    name: Option<String>,
    seconds: i32,
    remove: bool,
}
#[utoipa::path(get,path="/api/v2/admin/probe-templates",tag="operations",operation_id="probeTemplates",
 responses((status=200,body=[ProbeTemplate]),(status="default",body=ErrorEnvelope)))]
pub async fn templates<S: ops::ProbeTemplates>(
    State(operations): State<S>,
    Admin(_): Admin,
) -> Result<Json<Vec<ProbeTemplate>>> {
    Ok(Json(
        operations
            .templates()
            .await?
            .into_iter()
            .map(ProbeTemplate::from)
            .collect(),
    ))
}
#[utoipa::path(put,path="/api/v2/admin/probe-templates",tag="operations",operation_id="saveProbeTemplate",params(("Idempotency-Key"=String,Header)),request_body=TemplateEdit,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn save<S: ops::ProbeCommands>(
    State(commands): State<S>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<TemplateEdit>,
) -> Result<Json<String>> {
    let existing = existing(body.id.as_deref(), body.revision.as_deref())?;
    let cmd = authenticated(&actor, &h, existing.map(|(id, _)| id), &body)?;
    let change = ops::TemplateChange::new(
        existing,
        body.remove,
        body.name.map(text).transpose()?,
        body.seconds,
    )?;
    Ok(Json(commands.save_template(cmd, change).await?.to_string()))
}
#[derive(Deserialize)]
pub struct AccountQuery {
    accounts: String,
}
#[utoipa::path(get,path="/api/v2/admin/probe-templates/impact",tag="operations",operation_id="probeImpact",params(("accounts"=String,Query)),
 responses((status=200,body=[ProbeEffect]),(status="default",body=ErrorEnvelope)))]
pub async fn impact<S: ops::ProbeTemplates>(
    State(operations): State<S>,
    Admin(_): Admin,
    Query(q): Query<AccountQuery>,
) -> Result<Json<Vec<ProbeEffect>>> {
    let accounts = account_query(&q.accounts)?;
    Ok(Json(
        operations
            .probe_impact(&accounts)
            .await?
            .into_iter()
            .map(ProbeEffect::from)
            .collect(),
    ))
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ApplicationRequest {
    template_id: String,
    revision: String,
    targets: Vec<ProbeTarget>,
}
#[utoipa::path(post,path="/api/v2/admin/probe-templates/apply",tag="operations",operation_id="applyProbeTemplate",params(("Idempotency-Key"=String,Header)),request_body=ApplicationRequest,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn apply<S: ops::ProbeCommands>(
    State(commands): State<S>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<ApplicationRequest>,
) -> Result<Json<String>> {
    let cmd = authenticated(&actor, &h, None, &body)?;
    if !pool::resources::valid_batch_size(body.targets.len()) {
        return Err(Error::InvalidInput);
    }
    let targets = body
        .targets
        .iter()
        .map(|v| Ok((id(&v.id)?, id(&v.revision)?)))
        .collect::<Result<Vec<_>>>()?;
    Ok(Json(
        commands
            .apply_template(cmd, id(&body.template_id)?, id(&body.revision)?, targets)
            .await?
            .to_string(),
    ))
}

pub fn routes<S: ops::ProbeTemplates, C: ops::ProbeCommands>(settings: S, commands: C) -> Router {
    Router::new()
        .route(
            "/admin/probe-templates",
            get(templates::<S>)
                .with_state(settings.clone())
                .merge(put(save::<C>).with_state(commands.clone())),
        )
        .route(
            "/admin/probe-templates/impact",
            get(impact::<S>).with_state(settings),
        )
        .route(
            "/admin/probe-templates/apply",
            post(apply::<C>).with_state(commands),
        )
}
