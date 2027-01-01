use crate::http::{
    dto::datetime as instant,
    error::{Error, ErrorEnvelope},
    session::{Admin, User},
    write::{authenticated, id, metadata, text, typed_id},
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
pub struct TrafficBucket {
    bucket: String,
    dimension: String,
    requests: i64,
    errors: i64,
    units: String,
    billed: String,
    max_ms: i64,
}

impl From<ops::TrafficBucket> for TrafficBucket {
    fn from(row: ops::TrafficBucket) -> Self {
        Self {
            bucket: row.bucket,
            dimension: row.dimension,
            requests: row.requests,
            errors: row.errors,
            units: row.units,
            billed: row.billed,
            max_ms: row.max_ms,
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

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Preference {
    enabled: bool,
    hour_utc: i32,
}

impl From<ops::Preference> for Preference {
    fn from(row: ops::Preference) -> Self {
        Self {
            enabled: row.enabled,
            hour_utc: row.hour_utc,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ReportDelivery {
    id: String,
    kind: String,
    state: String,
    attempts: i32,
    created_at: String,
}

impl From<ops::ReportDelivery> for ReportDelivery {
    fn from(row: ops::ReportDelivery) -> Self {
        Self {
            id: row.id.to_string(),
            kind: row.kind,
            state: row.state,
            attempts: row.attempts,
            created_at: row.created_at,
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
            references: row.references.into_iter().map(|id| id.to_string()).collect(),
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
#[utoipa::path(get,path="/api/v2/traffic/minutes",tag="operations",operation_id="trafficMinutes",params(Series),
 responses((status=200,body=[TrafficBucket]),(status="default",body=ErrorEnvelope)))]
pub async fn traffic<S: ops::Traffic>(
    State(reports): State<S>,
    User(actor): User,
    Query(q): Query<Series>,
) -> Result<Json<Vec<TrafficBucket>>> {
    Ok(Json(
        reports
            .traffic_buckets(
                &actor,
                ops::TrafficFilter {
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
            .await?.into_iter().map(TrafficBucket::from).collect(),
    ))
}
#[derive(Serialize, Deserialize, ToSchema)]
pub struct MinuteRange {
    from: String,
    to: String,
}
#[utoipa::path(post,path="/api/v2/admin/traffic/rebuild",tag="operations",operation_id="rebuildMinutes",params(("Idempotency-Key"=String,Header)),request_body=MinuteRange,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn rebuild<S: ops::Telemetry>(
    State(telemetry): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<MinuteRange>,
) -> Result<Json<String>> {
    let cmd = authenticated(&actor, &h, None, &body)?;
    Ok(Json(
        telemetry
            .rebuild_minutes(cmd, instant(&body.from)?, instant(&body.to)?)
            .await?
            .to_string(),
    ))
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
    let expected = body.revision.parse::<i64>().ok().filter(|n| n.to_string() == body.revision);
    let policy = ops::OpsPolicy {
        revision: expected.unwrap_or_default(),
        active: body.active,
        passive: body.passive,
        retention_days: body.retention_days,
        slow_ms: body.slow_ms,
        hidden_models: body.hidden_models,
    };
    Ok(Json(telemetry.save_ops(cmd, expected, policy).await?.to_string()))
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
        crate::http::request_log::update(&config.level, config.seconds);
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
#[utoipa::path(get,path="/api/v2/admin/ops/reports",tag="operations",operation_id="reports",responses((status=200,body=Reports),(status="default",body=ErrorEnvelope)))]
pub(super) async fn reports<S: ops::Reports>(
    State((operations, MailConfigured(configured))): State<(S, MailConfigured)>,
    User(actor): User,
) -> Result<Json<Reports>> {
    if actor.require("moderation").is_err() {
        actor.require("operations")?
    }
    let (settings, deliveries) = operations.report_settings(actor.id).await?;
    Ok(Json(Reports {
        settings: settings.into(),
        deliveries: deliveries.into_iter().map(ReportDelivery::from).collect(),
        configured,
    }))
}
#[utoipa::path(put,path="/api/v2/admin/ops/reports",tag="operations",operation_id="subscribeReports",params(("Idempotency-Key"=String,Header)),request_body=Preference,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn subscribe<S: ops::ReportCommands>(
    State(commands): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Preference>,
) -> Result<Json<String>> {
    let meta = metadata(&h, None, &("report", &body))?;
    Ok(Json(
        commands
            .change_report(&actor, meta, Some(ops::Preference { enabled: body.enabled, hour_utc: body.hour_utc }))
            .await?
            .to_string(),
    ))
}
#[utoipa::path(post,path="/api/v2/admin/ops/reports",tag="operations",operation_id="testReport",params(("Idempotency-Key"=String,Header)),responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub(super) async fn test<C: ops::ReportCommands, R: ops::ReportResults>(
    State((commands, MailConfigured(configured), results)): State<(C, MailConfigured, R)>,
    User(actor): User,
    h: HeaderMap,
) -> Result<Json<String>> {
    let meta = metadata(&h, None, &"test")?;
    if !configured {
        actor.require("operations")?;
        let result = results
            .replay_test_report(&actor, meta)
            .await?
            .ok_or(Error::Unsatisfied)?;
        return Ok(Json(result.to_string()));
    }
    Ok(Json(
        commands
            .change_report(&actor, meta, None)
            .await?
            .to_string(),
    ))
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
    Ok(Json(operations.cleanup_preview(instant(&q.cutoff)?).await?.into()))
}
#[utoipa::path(get,path="/api/v2/admin/ops/cleanup",tag="operations",operation_id="cleanupTasks",
 responses((status=200,body=[Cleanup]),(status="default",body=ErrorEnvelope)))]
pub async fn jobs<S: ops::Settings>(
    State(operations): State<S>,
    User(actor): User,
) -> Result<Json<Vec<Cleanup>>> {
    actor.require("operations")?;
    Ok(Json(operations.cleanup_tasks().await?.into_iter().map(Cleanup::from).collect()))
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
            .clean_usage(
                cmd,
                ops::CleanupChange::Schedule(instant(&body.cutoff)?),
            )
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
    Ok(Json(operations.templates().await?.into_iter().map(ProbeTemplate::from).collect()))
}
#[utoipa::path(put,path="/api/v2/admin/probe-templates",tag="operations",operation_id="saveProbeTemplate",params(("Idempotency-Key"=String,Header)),request_body=TemplateEdit,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn save<S: ops::ProbeCommands>(
    State(commands): State<S>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<TemplateEdit>,
) -> Result<Json<String>> {
    if body.id.is_some() != body.revision.is_some() || body.remove == body.name.is_some() {
        return Err(Error::InvalidInput);
    }
    let template = body.id.as_deref().map(id).transpose()?;
    let cmd = authenticated(&actor, &h, template, &body)?;
    Ok(Json(
        commands
            .save_template(
                cmd,
                template.zip(body.revision.as_deref().map(id).transpose()?),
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
#[utoipa::path(get,path="/api/v2/admin/probe-templates/impact",tag="operations",operation_id="probeImpact",params(("accounts"=String,Query)),
 responses((status=200,body=[ProbeEffect]),(status="default",body=ErrorEnvelope)))]
pub async fn impact<S: ops::ProbeTemplates>(
    State(operations): State<S>,
    Admin(_): Admin,
    Query(q): Query<AccountQuery>,
) -> Result<Json<Vec<ProbeEffect>>> {
    let accounts = q.accounts.split(',').map(id).collect::<Result<Vec<_>>>()?;
    if !(1..=100).contains(&accounts.len()) {
        return Err(Error::InvalidInput);
    }
    Ok(Json(operations.probe_impact(&accounts).await?.into_iter().map(ProbeEffect::from).collect()))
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
    if !(1..=100).contains(&body.targets.len()) {
        return Err(Error::InvalidInput);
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

pub fn traffic_routes<T: ops::Traffic, C: ops::Telemetry>(traffic_reports: T, commands: C) -> Router {
    Router::new()
        .route("/traffic/minutes", get(traffic::<T>).with_state(traffic_reports))
        .route("/admin/traffic/rebuild", post(rebuild::<C>).with_state(commands))
}

pub fn settings_routes<S: ops::Settings, C: ops::SettingsCommands, T: ops::Telemetry>(
    settings: S, commands: C, telemetry: T,
) -> Router {
    Router::new()
        .route("/admin/ops/policy", get(policy::<S>).with_state(settings.clone())
            .merge(put(update::<T>).with_state(telemetry.clone())))
        .route("/admin/ops/log", get(level::<S>).with_state(settings.clone())
            .merge(put(set_level::<C>).with_state(commands.clone())))
        .route("/admin/ops/backup", get(backup_status::<S>).with_state(settings.clone())
            .merge(post(request_backup::<C>).with_state(commands)))
        .route("/admin/ops/cleanup", get(jobs::<S>).with_state(settings.clone())
            .merge(post(clean::<T>).with_state(telemetry.clone())))
        .route("/admin/ops/cleanup/preview", get(preview::<S>).with_state(settings))
        .route("/admin/ops/cleanup/{id}", delete(cancel::<T>).with_state(telemetry))
}

pub fn report_routes<S: ops::Reports, C: ops::ReportCommands, R: ops::ReportResults>(
    settings: S, commands: C, results: R, mail_configured: bool,
) -> Router {
    let mail = MailConfigured(mail_configured);
    Router::new().route("/admin/ops/reports", get(reports::<S>).with_state((settings, mail))
        .merge(put(subscribe::<C>).with_state(commands.clone()))
        .merge(post(test::<C, R>).with_state((commands, mail, results))))
}

pub fn probe_routes<S: ops::ProbeTemplates, C: ops::ProbeCommands>(settings: S, commands: C) -> Router {
    Router::new()
        .route("/admin/probe-templates", get(templates::<S>).with_state(settings.clone())
            .merge(put(save::<C>).with_state(commands.clone())))
        .route("/admin/probe-templates/impact", get(impact::<S>).with_state(settings))
        .route("/admin/probe-templates/apply", post(apply::<C>).with_state(commands))
}
