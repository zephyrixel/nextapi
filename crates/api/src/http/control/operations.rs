use crate::http::{
    dto::datetime as instant,
    error::{Error, ErrorEnvelope},
    session::{Admin, User},
    write::{authenticated, canonical_revision, id},
};
use application::operations as ops;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, get, post, put},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

pub mod probes;
pub mod reports;
pub mod traffic;

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OpsPolicy {
    revision: String,
    passive: bool,
    active: bool,
    retention_days: i32,
    slow_ms: i32,
    hidden_models: Vec<String>,
}

impl From<ops::OpsPolicy> for OpsPolicy {
    fn from(row: ops::OpsPolicy) -> Self {
        Self {
            revision: row.revision.to_string(),
            passive: row.passive,
            active: row.active,
            retention_days: row.retention_days,
            slow_ms: row.slow_ms,
            hidden_models: row.hidden_models,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct Cleanup {
    id: String,
    cutoff: String,
    status: String,
    removed: i64,
    created_at: String,
}

impl From<ops::Cleanup> for Cleanup {
    fn from(row: ops::Cleanup) -> Self {
        Self {
            id: row.id.to_string(),
            cutoff: row.cutoff,
            status: row.status,
            removed: row.removed,
            created_at: row.created_at,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CleanupPreview {
    buckets: i64,
    probes: i64,
    errors: i64,
}

impl From<ops::CleanupPreview> for CleanupPreview {
    fn from(row: ops::CleanupPreview) -> Self {
        Self {
            buckets: row.buckets,
            probes: row.probes,
            errors: row.errors,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct LogLevel {
    level: String,
    seconds: i32,
}

impl From<ops::LogLevel> for LogLevel {
    fn from(row: ops::LogLevel) -> Self {
        Self {
            level: row.level,
            seconds: row.seconds,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct BackupStatus {
    online: bool,
    checked_at: Option<String>,
    request_id: Option<String>,
    requested_at: Option<String>,
    phase: String,
    finished_at: Option<String>,
}

impl From<ops::BackupStatus> for BackupStatus {
    fn from(row: ops::BackupStatus) -> Self {
        Self {
            online: row.online,
            checked_at: row.checked_at,
            request_id: row.request_id.map(|id| id.to_string()),
            requested_at: row.requested_at,
            phase: row.phase,
            finished_at: row.finished_at,
        }
    }
}

#[utoipa::path(get,path="/api/v2/admin/ops/policy",tag="operations",operation_id="opsPolicy",responses((status=200,body=OpsPolicy),(status="default",body=ErrorEnvelope)))]
pub async fn policy<S: ops::Settings>(
    State(operations): State<S>,
    User(actor): User,
) -> Result<Json<OpsPolicy>> {
    actor.require("operations")?;
    Ok(Json(operations.ops_policy().await?.into()))
}
#[utoipa::path(put,path="/api/v2/admin/ops/policy",tag="operations",operation_id="saveOpsPolicy",params(("Idempotency-Key"=String,Header)),request_body=OpsPolicy,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn update<S: ops::Telemetry>(
    State(telemetry): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<OpsPolicy>,
) -> Result<Json<String>> {
    let cmd = authenticated(&actor, &h, None, &("policy", &body))?;
    let expected = canonical_revision(&body.revision);
    let policy = ops::OpsPolicy {
        revision: expected.unwrap_or_default(),
        active: body.active,
        passive: body.passive,
        retention_days: body.retention_days,
        slow_ms: body.slow_ms,
        hidden_models: body.hidden_models,
    };
    Ok(Json(
        telemetry.save_ops(cmd, expected, policy).await?.to_string(),
    ))
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LogRequest {
    level: Option<String>,
    seconds: i32,
}
#[utoipa::path(get,path="/api/v2/admin/ops/log",tag="operations",operation_id="logLevel",responses((status=200,body=LogLevel),(status="default",body=ErrorEnvelope)))]
pub async fn level<S: ops::Settings>(
    State(operations): State<S>,
    User(actor): User,
) -> Result<Json<LogLevel>> {
    actor.require("operations")?;
    Ok(Json(operations.log_level().await?.into()))
}
#[utoipa::path(put,path="/api/v2/admin/ops/log",tag="operations",operation_id="setLogLevel",params(("Idempotency-Key"=String,Header)),request_body=LogRequest,
 responses((status=200,body=LogLevel),(status="default",body=ErrorEnvelope)))]
pub async fn set_level<S: ops::SettingsCommands>(
    State(commands): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<LogRequest>,
) -> Result<Json<LogLevel>> {
    let cmd = authenticated(&actor, &h, None, &("log", &body))?;
    let (config, changed) = commands
        .set_log(cmd, body.level.as_deref(), body.seconds)
        .await?;
    if changed {
        crate::http::request_log::update(&config.level, config.seconds);
    }
    Ok(Json(config.into()))
}

#[utoipa::path(get,path="/api/v2/admin/ops/backup",tag="operations",operation_id="backupStatus",
 responses((status=200,body=BackupStatus),(status="default",body=ErrorEnvelope)))]
pub async fn backup_status<S: ops::Settings>(
    State(operations): State<S>,
    Admin(_): Admin,
) -> Result<Json<BackupStatus>> {
    Ok(Json(operations.backup_status().await?.into()))
}

// No client-supplied commands, source, paths or restore options.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupRequest {}

#[utoipa::path(post,path="/api/v2/admin/ops/backup",tag="operations",operation_id="requestBackup",params(("Idempotency-Key"=String,Header)),request_body=BackupRequest,
 responses((status=202,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn request_backup<S: ops::SettingsCommands>(
    State(commands): State<S>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<BackupRequest>,
) -> Result<(StatusCode, Json<String>)> {
    let cmd = authenticated(&actor, &h, None, &body)?;
    let id = commands.request_backup(cmd).await?;
    Ok((StatusCode::ACCEPTED, Json(id.to_string())))
}

#[derive(Serialize, Deserialize, ToSchema, IntoParams)]
#[into_params(parameter_in=Query)]
pub struct Retention {
    cutoff: String,
}
#[utoipa::path(get,path="/api/v2/admin/ops/cleanup/preview",tag="operations",operation_id="previewCleanup",params(Retention),
 responses((status=200,body=CleanupPreview),(status="default",body=ErrorEnvelope)))]
pub async fn preview<S: ops::Settings>(
    State(operations): State<S>,
    User(actor): User,
    Query(q): Query<Retention>,
) -> Result<Json<CleanupPreview>> {
    actor.require("operations")?;
    Ok(Json(
        operations
            .cleanup_preview(instant(&q.cutoff)?)
            .await?
            .into(),
    ))
}
#[utoipa::path(get,path="/api/v2/admin/ops/cleanup",tag="operations",operation_id="cleanupTasks",
 responses((status=200,body=[Cleanup]),(status="default",body=ErrorEnvelope)))]
pub async fn jobs<S: ops::Settings>(
    State(operations): State<S>,
    User(actor): User,
) -> Result<Json<Vec<Cleanup>>> {
    actor.require("operations")?;
    Ok(Json(
        operations
            .cleanup_tasks()
            .await?
            .into_iter()
            .map(Cleanup::from)
            .collect(),
    ))
}
#[utoipa::path(post,path="/api/v2/admin/ops/cleanup",tag="operations",operation_id="cleanupUsage",params(("Idempotency-Key"=String,Header)),request_body=Retention,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn clean<S: ops::Telemetry>(
    State(telemetry): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Retention>,
) -> Result<Json<String>> {
    let cmd = authenticated(&actor, &h, None, &("cleanup", &body))?;
    Ok(Json(
        telemetry
            .clean_usage(cmd, ops::CleanupChange::Schedule(instant(&body.cutoff)?))
            .await?
            .to_string(),
    ))
}
#[utoipa::path(delete,path="/api/v2/admin/ops/cleanup/{id}",tag="operations",operation_id="cancelCleanup",params(("id"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn cancel<S: ops::Telemetry>(
    State(telemetry): State<S>,
    User(actor): User,
    h: HeaderMap,
    Path(key): Path<String>,
) -> Result<Json<String>> {
    let job = id(&key)?;
    let cmd = authenticated(&actor, &h, Some(job), &"cancel")?;
    Ok(Json(
        telemetry
            .clean_usage(cmd, ops::CleanupChange::Cancel(job))
            .await?
            .to_string(),
    ))
}

pub fn settings_routes<S: ops::Settings, C: ops::SettingsCommands, T: ops::Telemetry>(
    settings: S,
    commands: C,
    telemetry: T,
) -> Router {
    Router::new()
        .route(
            "/admin/ops/policy",
            get(policy::<S>)
                .with_state(settings.clone())
                .merge(put(update::<T>).with_state(telemetry.clone())),
        )
        .route(
            "/admin/ops/log",
            get(level::<S>)
                .with_state(settings.clone())
                .merge(put(set_level::<C>).with_state(commands.clone())),
        )
        .route(
            "/admin/ops/backup",
            get(backup_status::<S>)
                .with_state(settings.clone())
                .merge(post(request_backup::<C>).with_state(commands)),
        )
        .route(
            "/admin/ops/cleanup",
            get(jobs::<S>)
                .with_state(settings.clone())
                .merge(post(clean::<T>).with_state(telemetry.clone())),
        )
        .route(
            "/admin/ops/cleanup/preview",
            get(preview::<S>).with_state(settings),
        )
        .route(
            "/admin/ops/cleanup/{id}",
            delete(cancel::<T>).with_state(telemetry),
        )
}
