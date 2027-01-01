use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use axum::{
    Router,
    routing::{delete, get, post, put},
};
use serde::{Deserialize, Serialize};
use storage::pg::{operations::*, telemetry::*};
use utoipa::{IntoParams, ToSchema};

pub fn routes(db: &storage::PgPools, mail_configured: bool) -> Router {
    let mail_configured = MailConfigured(mail_configured);
    Router::new()
        .route(
            "/traffic/minutes",
            get(traffic).with_state(db.traffic_reports()),
        )
        .route(
            "/admin/traffic/rebuild",
            post(rebuild).with_state(db.telemetry()),
        )
        .route(
            "/admin/ops/policy",
            get(policy)
                .with_state(db.operations())
                .merge(put(update).with_state(db.telemetry())),
        )
        .route(
            "/admin/ops/log",
            get(level)
                .with_state(db.operations())
                .merge(put(set_level).with_state(db.operation_commands())),
        )
        .route(
            "/admin/ops/reports",
            get(reports)
                .with_state((db.operations(), mail_configured))
                .merge(put(subscribe).with_state(db.operation_commands()))
                .merge(post(test).with_state((
                    db.operation_commands(),
                    mail_configured,
                    db.operation_results(),
                ))),
        )
        .route(
            "/admin/ops/backup",
            get(backup_status)
                .with_state(db.operations())
                .merge(post(request_backup).with_state(db.operation_commands())),
        )
        .route(
            "/admin/ops/cleanup",
            get(jobs)
                .with_state(db.operations())
                .merge(post(clean).with_state(db.telemetry())),
        )
        .route(
            "/admin/ops/cleanup/preview",
            get(preview).with_state(db.operations()),
        )
        .route(
            "/admin/ops/cleanup/{id}",
            delete(cancel).with_state(db.telemetry()),
        )
        .route(
            "/admin/probe-templates",
            get(templates)
                .with_state(db.operations())
                .merge(put(save).with_state(db.operation_commands())),
        )
        .route(
            "/admin/probe-templates/impact",
            get(impact).with_state(db.operations()),
        )
        .route(
            "/admin/probe-templates/apply",
            post(apply).with_state(db.operation_commands()),
        )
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
fn selection<T: TryFrom<i64, Error = core_types::IdError>>(
    value: Option<String>,
) -> Result<Vec<T>> {
    value.map_or_else(|| Ok(vec![]), |s| s.split(',').map(typed_id).collect())
}
#[utoipa::path(get,path="/api/v2/traffic/minutes",operation_id="trafficMinutes",params(Series),
 responses((status=200,body=[TrafficBucket]),(status="default",body=ErrorEnvelope)))]
pub async fn traffic(
    State(reports): State<storage::PgTrafficReports>,
    User(actor): User,
    Query(q): Query<Series>,
) -> Result<Json<Vec<TrafficBucket>>> {
    Ok(Json(
        reports
            .traffic_buckets(
                &actor,
                TrafficFilter {
                    start: instant(&q.from)?,
                    end: instant(&q.to)?,
                    source: &q.source,
                    dimension: &q.dimension,
                    interval: &q.interval,
                    group: q.group_id.as_deref().map(typed_id).transpose()?,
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
    State(telemetry): State<storage::PgTelemetry>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<MinuteRange>,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "analytics", None, &body)?;
    Ok(Json(
        telemetry
            .rebuild_minutes(cmd, instant(&body.from)?, instant(&body.to)?)
            .await?
            .to_string(),
    ))
}

#[utoipa::path(get,path="/api/v2/admin/ops/policy",operation_id="opsPolicy",responses((status=200,body=OpsPolicy),(status="default",body=ErrorEnvelope)))]
pub async fn policy(
    State(operations): State<storage::PgOperations>,
    User(actor): User,
) -> Result<Json<OpsPolicy>> {
    actor.require("operations")?;
    Ok(Json(operations.ops_policy().await?))
}
#[utoipa::path(put,path="/api/v2/admin/ops/policy",operation_id="saveOpsPolicy",params(("Idempotency-Key"=String,Header)),request_body=OpsPolicy,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn update(
    State(telemetry): State<storage::PgTelemetry>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<OpsPolicy>,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "operations", None, &("policy", &body))?;
    Ok(Json(telemetry.save_ops(cmd, body).await?.to_string()))
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LogRequest {
    level: Option<String>,
    seconds: i32,
}
#[utoipa::path(get,path="/api/v2/admin/ops/log",operation_id="logLevel",responses((status=200,body=LogLevel),(status="default",body=ErrorEnvelope)))]
pub async fn level(
    State(operations): State<storage::PgOperations>,
    User(actor): User,
) -> Result<Json<LogLevel>> {
    actor.require("operations")?;
    Ok(Json(operations.log_level().await?))
}
#[utoipa::path(put,path="/api/v2/admin/ops/log",operation_id="setLogLevel",params(("Idempotency-Key"=String,Header)),request_body=LogRequest,
 responses((status=200,body=LogLevel),(status="default",body=ErrorEnvelope)))]
pub async fn set_level(
    State(commands): State<storage::PgOperationCommands>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<LogRequest>,
) -> Result<Json<LogLevel>> {
    let cmd = command(&actor, &h, "operations", None, &("log", &body))?;
    let changed = commands
        .set_log(cmd, body.level.as_deref(), body.seconds)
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
        api::http::request_log::update(&config.level, config.seconds);
    }
    Ok(Json(config))
}

#[derive(Clone, Copy)]
pub(super) struct MailConfigured(bool);

#[derive(Serialize, ToSchema)]
pub struct Reports {
    settings: Preference,
    deliveries: Vec<ReportDelivery>,
    configured: bool,
}
#[utoipa::path(get,path="/api/v2/admin/ops/reports",operation_id="reports",responses((status=200,body=Reports),(status="default",body=ErrorEnvelope)))]
pub(super) async fn reports(
    State((operations, MailConfigured(configured))): State<(storage::PgOperations, MailConfigured)>,
    User(actor): User,
) -> Result<Json<Reports>> {
    if actor.require("moderation").is_err() {
        actor.require("operations")?
    }
    let (settings, deliveries) = operations.report_settings(actor.id).await?;
    Ok(Json(Reports {
        settings,
        deliveries,
        configured,
    }))
}
#[utoipa::path(put,path="/api/v2/admin/ops/reports",operation_id="subscribeReports",params(("Idempotency-Key"=String,Header)),request_body=Preference,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn subscribe(
    State(commands): State<storage::PgOperationCommands>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Preference>,
) -> Result<Json<String>> {
    let action = if actor.require("operations").is_ok() {
        "operations"
    } else {
        "moderation"
    };
    let cmd = command(&actor, &h, action, None, &("report", &body))?;
    Ok(Json(
        commands.change_report(cmd, Some(body)).await?.to_string(),
    ))
}
#[utoipa::path(post,path="/api/v2/admin/ops/reports",operation_id="testReport",params(("Idempotency-Key"=String,Header)),responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub(super) async fn test(
    State((commands, MailConfigured(configured), results)): State<(
        storage::PgOperationCommands,
        MailConfigured,
        storage::PgOperationResults,
    )>,
    User(actor): User,
    h: HeaderMap,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "operations", None, &"test")?;
    if !configured {
        actor.require("operations")?;
        let result = results
            .replay_admin(&cmd)
            .await?
            .ok_or(ErrorCode::Unsatisfied)?;
        return Ok(Json(result.to_string()));
    }
    Ok(Json(commands.change_report(cmd, None).await?.to_string()))
}

#[utoipa::path(get,path="/api/v2/admin/ops/backup",operation_id="backupStatus",
 responses((status=200,body=BackupStatus),(status="default",body=ErrorEnvelope)))]
pub async fn backup_status(
    State(operations): State<storage::PgOperations>,
    Admin(_): Admin,
) -> Result<Json<BackupStatus>> {
    Ok(Json(operations.backup_status().await?))
}

// No client-supplied commands, source, paths or restore options.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupRequest {}

#[utoipa::path(post,path="/api/v2/admin/ops/backup",operation_id="requestBackup",params(("Idempotency-Key"=String,Header)),request_body=BackupRequest,
 responses((status=202,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn request_backup(
    State(commands): State<storage::PgOperationCommands>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<BackupRequest>,
) -> Result<(StatusCode, Json<String>)> {
    let cmd = command(&actor, &h, "backup", None, &body)?;
    let id = commands.request_backup(cmd).await?;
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
    State(operations): State<storage::PgOperations>,
    User(actor): User,
    Query(q): Query<Retention>,
) -> Result<Json<CleanupPreview>> {
    actor.require("operations")?;
    Ok(Json(operations.cleanup_preview(instant(&q.cutoff)?).await?))
}
#[utoipa::path(get,path="/api/v2/admin/ops/cleanup",operation_id="cleanupTasks",
 responses((status=200,body=[Cleanup]),(status="default",body=ErrorEnvelope)))]
pub async fn jobs(
    State(operations): State<storage::PgOperations>,
    User(actor): User,
) -> Result<Json<Vec<Cleanup>>> {
    actor.require("operations")?;
    Ok(Json(operations.cleanup_tasks().await?))
}
#[utoipa::path(post,path="/api/v2/admin/ops/cleanup",operation_id="cleanupUsage",params(("Idempotency-Key"=String,Header)),request_body=Retention,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn clean(
    State(telemetry): State<storage::PgTelemetry>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Retention>,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "operations", None, &("cleanup", &body))?;
    Ok(Json(
        telemetry
            .clean_usage(cmd, Some(instant(&body.cutoff)?))
            .await?
            .to_string(),
    ))
}
#[utoipa::path(delete,path="/api/v2/admin/ops/cleanup/{id}",operation_id="cancelCleanup",params(("id"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn cancel(
    State(telemetry): State<storage::PgTelemetry>,
    User(actor): User,
    h: HeaderMap,
    Path(key): Path<String>,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "operations", Some(id(&key)?), &"cancel")?;
    Ok(Json(telemetry.clean_usage(cmd, None).await?.to_string()))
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
    State(operations): State<storage::PgOperations>,
    Admin(_): Admin,
) -> Result<Json<Vec<ProbeTemplate>>> {
    Ok(Json(operations.templates().await?))
}
#[utoipa::path(put,path="/api/v2/admin/probe-templates",operation_id="saveProbeTemplate",params(("Idempotency-Key"=String,Header)),request_body=TemplateEdit,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn save(
    State(commands): State<storage::PgOperationCommands>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<TemplateEdit>,
) -> Result<Json<String>> {
    if body.id.is_some() != body.revision.is_some() || body.remove == body.name.is_some() {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = command(
        &actor,
        &h,
        "probe_template",
        body.id.as_deref().map(id).transpose()?,
        &body,
    )?;
    Ok(Json(
        commands
            .save_template(
                cmd,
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
    State(operations): State<storage::PgOperations>,
    Admin(_): Admin,
    Query(q): Query<AccountQuery>,
) -> Result<Json<Vec<ProbeEffect>>> {
    let accounts = q.accounts.split(',').map(id).collect::<Result<Vec<_>>>()?;
    if !(1..=100).contains(&accounts.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(Json(operations.probe_impact(&accounts).await?))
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
    State(commands): State<storage::PgOperationCommands>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<ApplicationRequest>,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "apply_probe_template", None, &body)?;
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
        commands
            .apply_template(
                cmd,
                id(&body.template_id)?,
                id(&body.revision)?,
                &accounts,
                &versions,
            )
            .await?
            .to_string(),
    ))
}
