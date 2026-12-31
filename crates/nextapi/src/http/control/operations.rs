use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use axum::{
    Router,
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};
use storage::pg::{operations::*, telemetry::*};
use utoipa::{IntoParams, ToSchema};

pub fn routes() -> Router<Services> {
    Router::new()
        .route("/traffic/minutes", get(traffic))
        .route("/admin/traffic/rebuild", post(rebuild))
        .route("/admin/ops/policy", get(policy).put(update))
        .route("/admin/ops/log", get(level).put(set_level))
        .route("/admin/ops/reports", get(reports).put(subscribe).post(test))
        .route("/admin/ops/backup", get(backup_status).post(request_backup))
        .route("/admin/ops/cleanup", get(jobs).post(clean))
        .route("/admin/ops/cleanup/preview", get(preview))
        .route("/admin/ops/cleanup/{id}", delete(cancel))
        .route("/admin/probe-templates", get(templates).put(save))
        .route("/admin/probe-templates/impact", get(impact))
        .route("/admin/probe-templates/apply", post(apply))
}
#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
pub struct Series {
    from: String,
    to: String,
    source: String,
    dimension: String,
    interval: String,
    group_id: Option<String>,
    users: Option<String>,
    grants: Option<String>,
    raw: Option<bool>,
}
fn selection(value: Option<String>) -> Result<Vec<i64>> {
    value.map_or_else(|| Ok(vec![]), |s| s.split(',').map(id).collect())
}
#[utoipa::path(get,path="/api/v2/traffic/minutes",operation_id="trafficMinutes",params(Series),
 responses((status=200,body=[TrafficBucket]),(status="default",body=ErrorEnvelope)))]
pub async fn traffic(
    State(app): State<Services>,
    User(actor): User,
    Query(q): Query<Series>,
) -> Result<Json<Vec<TrafficBucket>>> {
    Ok(Json(
        app.store
            .traffic_buckets(
                &actor,
                TrafficFilter {
                    start: instant(&q.from)?,
                    end: instant(&q.to)?,
                    source: &q.source,
                    dimension: &q.dimension,
                    interval: &q.interval,
                    group: q.group_id.as_deref().map(id).transpose()?,
                    users: selection(q.users)?,
                    grants: selection(q.grants)?,
                    raw: q.raw.unwrap_or(false),
                },
            )
            .await?,
    ))
}
#[derive(Serialize, Deserialize, ToSchema)]
pub struct MinuteRange {
    from: String,
    to: String,
}
#[utoipa::path(post,path="/api/v2/admin/traffic/rebuild",operation_id="rebuildMinutes",params(("Idempotency-Key"=String,Header)),request_body=MinuteRange,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn rebuild(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<MinuteRange>,
) -> Result<Json<String>> {
    let cmd = command(actor.id, &h, "analytics", None, &body)?;
    Ok(Json(
        app.store
            .rebuild_minutes(
                cmd,
                actor.revision,
                instant(&body.from)?,
                instant(&body.to)?,
            )
            .await?
            .to_string(),
    ))
}

#[utoipa::path(get,path="/api/v2/admin/ops/policy",operation_id="opsPolicy",responses((status=200,body=OpsPolicy),(status="default",body=ErrorEnvelope)))]
pub async fn policy(State(app): State<Services>, User(actor): User) -> Result<Json<OpsPolicy>> {
    actor.require("operations")?;
    Ok(Json(app.store.ops_policy().await?))
}
#[utoipa::path(put,path="/api/v2/admin/ops/policy",operation_id="saveOpsPolicy",params(("Idempotency-Key"=String,Header)),request_body=OpsPolicy,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn update(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<OpsPolicy>,
) -> Result<Json<String>> {
    let cmd = command(actor.id, &h, "operations", None, &("policy", &body))?;
    Ok(Json(
        app.store
            .save_ops(cmd, actor.revision, body)
            .await?
            .to_string(),
    ))
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LogRequest {
    level: Option<String>,
    seconds: i32,
}
#[utoipa::path(get,path="/api/v2/admin/ops/log",operation_id="logLevel",responses((status=200,body=LogLevel),(status="default",body=ErrorEnvelope)))]
pub async fn level(State(app): State<Services>, User(actor): User) -> Result<Json<LogLevel>> {
    actor.require("operations")?;
    Ok(Json(app.store.log_level().await?))
}
#[utoipa::path(put,path="/api/v2/admin/ops/log",operation_id="setLogLevel",params(("Idempotency-Key"=String,Header)),request_body=LogRequest,
 responses((status=200,body=LogLevel),(status="default",body=ErrorEnvelope)))]
pub async fn set_level(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<LogRequest>,
) -> Result<Json<LogLevel>> {
    let cmd = command(actor.id, &h, "operations", None, &("log", &body))?;
    let changed = app
        .store
        .set_log(cmd, actor.revision, body.level.as_deref(), body.seconds)
        .await?;
    // A write acknowledges the requested duration. GET reports the live countdown.
    let config = LogLevel {
        seconds: if body.level.is_some() {
            body.seconds
        } else {
            0
        },
        level: body.level.unwrap_or_else(|| "warn".into()),
    };
    if changed {
        crate::operations::update(&config);
    }
    Ok(Json(config))
}

#[derive(Serialize, ToSchema)]
pub struct Reports {
    settings: Preference,
    deliveries: Vec<ReportDelivery>,
    configured: bool,
}
#[utoipa::path(get,path="/api/v2/admin/ops/reports",operation_id="reports",responses((status=200,body=Reports),(status="default",body=ErrorEnvelope)))]
pub async fn reports(State(app): State<Services>, User(actor): User) -> Result<Json<Reports>> {
    if actor.require("moderation").is_err() {
        actor.require("operations")?
    }
    let (settings, deliveries) = app.store.report_settings(actor.id).await?;
    Ok(Json(Reports {
        settings,
        deliveries,
        configured: app.integrations().is_some_and(|i| i.email.is_some()),
    }))
}
#[utoipa::path(put,path="/api/v2/admin/ops/reports",operation_id="subscribeReports",params(("Idempotency-Key"=String,Header)),request_body=Preference,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn subscribe(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Preference>,
) -> Result<Json<String>> {
    let action = if actor.require("operations").is_ok() {
        "operations"
    } else {
        "moderation"
    };
    let cmd = command(actor.id, &h, action, None, &("report", &body))?;
    Ok(Json(
        app.store
            .change_report(cmd, actor.revision, Some(body))
            .await?
            .to_string(),
    ))
}
#[utoipa::path(post,path="/api/v2/admin/ops/reports",operation_id="testReport",params(("Idempotency-Key"=String,Header)),responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn test(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
) -> Result<Json<String>> {
    let cmd = command(actor.id, &h, "operations", None, &"test")?;
    if !app.integrations().is_some_and(|i| i.email.is_some()) {
        actor.require("operations")?;
        let result = app
            .store
            .replay(&cmd)
            .await?
            .ok_or(ErrorCode::Unsatisfied)?;
        return Ok(Json(result.to_string()));
    }
    Ok(Json(
        app.store
            .change_report(cmd, actor.revision, None)
            .await?
            .to_string(),
    ))
}

#[utoipa::path(get,path="/api/v2/admin/ops/backup",operation_id="backupStatus",
 responses((status=200,body=BackupStatus),(status="default",body=ErrorEnvelope)))]
pub async fn backup_status(
    State(app): State<Services>,
    Admin(_): Admin,
) -> Result<Json<BackupStatus>> {
    Ok(Json(app.store.backup_status().await?))
}

// No client-supplied commands, source, paths or restore options.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupRequest {}

#[utoipa::path(post,path="/api/v2/admin/ops/backup",operation_id="requestBackup",params(("Idempotency-Key"=String,Header)),request_body=BackupRequest,
 responses((status=202,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn request_backup(
    State(app): State<Services>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<BackupRequest>,
) -> Result<(StatusCode, Json<String>)> {
    let cmd = command(actor.id, &h, "backup", None, &body)?;
    let id = app.store.request_backup(cmd, actor.revision).await?;
    Ok((StatusCode::ACCEPTED, Json(id.to_string())))
}

#[derive(Serialize, Deserialize, ToSchema, IntoParams)]
#[into_params(parameter_in=Query)]
pub struct Retention {
    cutoff: String,
}
#[utoipa::path(get,path="/api/v2/admin/ops/cleanup/preview",operation_id="previewCleanup",params(Retention),
 responses((status=200,body=CleanupPreview),(status="default",body=ErrorEnvelope)))]
pub async fn preview(
    State(app): State<Services>,
    User(actor): User,
    Query(q): Query<Retention>,
) -> Result<Json<CleanupPreview>> {
    actor.require("operations")?;
    Ok(Json(app.store.cleanup_preview(instant(&q.cutoff)?).await?))
}
#[utoipa::path(get,path="/api/v2/admin/ops/cleanup",operation_id="cleanupTasks",
 responses((status=200,body=[Cleanup]),(status="default",body=ErrorEnvelope)))]
pub async fn jobs(State(app): State<Services>, User(actor): User) -> Result<Json<Vec<Cleanup>>> {
    actor.require("operations")?;
    Ok(Json(app.store.cleanup_tasks().await?))
}
#[utoipa::path(post,path="/api/v2/admin/ops/cleanup",operation_id="cleanupUsage",params(("Idempotency-Key"=String,Header)),request_body=Retention,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn clean(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Retention>,
) -> Result<Json<String>> {
    let cmd = command(actor.id, &h, "operations", None, &("cleanup", &body))?;
    Ok(Json(
        app.store
            .clean_usage(cmd, actor.revision, Some(instant(&body.cutoff)?))
            .await?
            .to_string(),
    ))
}
#[utoipa::path(delete,path="/api/v2/admin/ops/cleanup/{id}",operation_id="cancelCleanup",params(("id"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn cancel(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Path(key): Path<String>,
) -> Result<Json<String>> {
    let cmd = command(actor.id, &h, "operations", Some(id(&key)?), &"cancel")?;
    Ok(Json(
        app.store
            .clean_usage(cmd, actor.revision, None)
            .await?
            .to_string(),
    ))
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
#[utoipa::path(get,path="/api/v2/admin/probe-templates",operation_id="probeTemplates",
 responses((status=200,body=[ProbeTemplate]),(status="default",body=ErrorEnvelope)))]
pub async fn templates(
    State(app): State<Services>,
    Admin(_): Admin,
) -> Result<Json<Vec<ProbeTemplate>>> {
    Ok(Json(app.store.templates().await?))
}
#[utoipa::path(put,path="/api/v2/admin/probe-templates",operation_id="saveProbeTemplate",params(("Idempotency-Key"=String,Header)),request_body=TemplateEdit,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn save(
    State(app): State<Services>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<TemplateEdit>,
) -> Result<Json<String>> {
    if body.id.is_some() != body.revision.is_some() || body.remove == body.name.is_some() {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = command(
        actor.id,
        &h,
        "probe_template",
        body.id.as_deref().map(id).transpose()?,
        &body,
    )?;
    Ok(Json(
        app.store
            .save_template(
                cmd,
                actor.revision,
                body.revision.as_deref().map(id).transpose()?,
                body.name.map(text).transpose()?,
                body.seconds,
            )
            .await?
            .to_string(),
    ))
}
#[derive(Deserialize)]
pub struct AccountQuery {
    accounts: String,
}
#[utoipa::path(get,path="/api/v2/admin/probe-templates/impact",operation_id="probeImpact",params(("accounts"=String,Query)),
 responses((status=200,body=[ProbeEffect]),(status="default",body=ErrorEnvelope)))]
pub async fn impact(
    State(app): State<Services>,
    Admin(_): Admin,
    Query(q): Query<AccountQuery>,
) -> Result<Json<Vec<ProbeEffect>>> {
    let accounts = selection(Some(q.accounts))?;
    if !(1..=100).contains(&accounts.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(Json(app.store.probe_impact(&accounts).await?))
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ApplicationRequest {
    template_id: String,
    revision: String,
    targets: Vec<ProbeTarget>,
}
#[utoipa::path(post,path="/api/v2/admin/probe-templates/apply",operation_id="applyProbeTemplate",params(("Idempotency-Key"=String,Header)),request_body=ApplicationRequest,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn apply(
    State(app): State<Services>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<ApplicationRequest>,
) -> Result<Json<String>> {
    let cmd = command(actor.id, &h, "apply_probe_template", None, &body)?;
    if !(1..=100).contains(&body.targets.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    let accounts = body
        .targets
        .iter()
        .map(|v| id(&v.id))
        .collect::<Result<Vec<_>>>()?;
    let versions = body
        .targets
        .iter()
        .map(|v| id(&v.revision))
        .collect::<Result<Vec<_>>>()?;
    Ok(Json(
        app.store
            .apply_template(
                cmd,
                actor.revision,
                id(&body.template_id)?,
                id(&body.revision)?,
                &accounts,
                &versions,
            )
            .await?
            .to_string(),
    ))
}
