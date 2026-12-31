use super::state::{Monitoring, SignalCommands, UserSignals};
use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

#[derive(Serialize, ToSchema)]
pub struct InboxItem {
    id: String,
    kind: String,
    resource_id: String,
    created_at: String,
}
#[utoipa::path(get,path="/api/v2/inbox",operation_id="inbox",
 responses((status=200,body=[InboxItem]),(status="default",body=ErrorEnvelope)))]
pub async fn inbox(
    State(UserSignals(signals)): State<UserSignals>,
    User(actor): User,
) -> Result<Json<Vec<InboxItem>>> {
    Ok(Json(
        signals
            .signals(actor.id.try_into()?)
            .await?
            .into_iter()
            .map(|s| InboxItem {
                id: s.id.to_string(),
                kind: s.kind,
                resource_id: s.resource_id.to_string(),
                created_at: s.created_at.to_rfc3339(),
            })
            .collect(),
    ))
}

#[derive(Serialize, ToSchema)]
pub struct AvailabilityView {
    group_id: String,
    at: String,
    healthy: i64,
    failed: i64,
    unknown: i64,
    stale: bool,
}
#[utoipa::path(get,path="/api/v2/availability",operation_id="availability",
 responses((status=200,body=[AvailabilityView]),(status="default",body=ErrorEnvelope)))]
pub async fn availability(
    State(UserSignals(signals)): State<UserSignals>,
    User(actor): User,
) -> Result<Json<Vec<AvailabilityView>>> {
    let cutoff = chrono::Utc::now() - chrono::Duration::minutes(10);
    Ok(Json(
        signals
            .availability(&actor)
            .await?
            .into_iter()
            .map(|s| AvailabilityView {
                group_id: s.group_id.to_string(),
                at: s.at.to_rfc3339(),
                healthy: s.healthy,
                failed: s.failed,
                unknown: s.unknown,
                stale: s.at < cutoff,
            })
            .collect(),
    ))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
pub struct TrafficQuery {
    group_id: Option<String>,
    user_id: Option<String>,
    grant_id: Option<String>,
}
#[derive(Serialize, ToSchema)]
pub struct TrafficView {
    as_of: String,
    hours: Vec<Hourly>,
    calls: Vec<RecentCall>,
    errors: Vec<Fault>,
    total: i64,
    charged: String,
}
#[derive(Serialize, ToSchema)]
pub struct Hourly {
    hour: String,
    requests: i64,
    failed: i64,
    p50_ms: Option<i64>,
    p95_ms: Option<i64>,
    p99_ms: Option<i64>,
}
#[derive(Serialize, ToSchema)]
pub struct RecentCall {
    call_id: String,
    user_id: String,
    grant_id: String,
    model: String,
    state: String,
    created_at: String,
    amount: Option<String>,
    attempts: i64,
}
#[derive(Serialize, ToSchema)]
pub struct Fault {
    call_id: String,
    user_id: String,
    grant_id: String,
    group_id: String,
    cause: String,
    duration_ms: i32,
    at: String,
    resolved: bool,
}
#[utoipa::path(get,path="/api/v2/admin/traffic",operation_id="traffic",params(TrafficQuery),
 responses((status=200,body=TrafficView),(status="default",body=ErrorEnvelope)))]
pub async fn traffic(
    State(Monitoring(monitoring)): State<Monitoring>,
    Admin(_): Admin,
    Query(q): Query<TrafficQuery>,
) -> Result<Json<TrafficView>> {
    let as_of = chrono::Utc::now().to_rfc3339();
    let (hours, calls, errors) = monitoring
        .traffic(
            q.group_id.as_deref().map(typed_id).transpose()?,
            q.user_id.as_deref().map(typed_id).transpose()?,
            q.grant_id.as_deref().map(typed_id).transpose()?,
        )
        .await?;
    let (total, charged) = calls
        .first()
        .map_or((0, "0".into()), |c| (c.total, c.charged.clone()));
    Ok(Json(TrafficView {
        as_of,
        total,
        charged,
        hours: hours
            .into_iter()
            .map(|h| Hourly {
                hour: h.hour.to_rfc3339(),
                requests: h.requests,
                failed: h.failed,
                p50_ms: h.p50_ms,
                p95_ms: h.p95_ms,
                p99_ms: h.p99_ms,
            })
            .collect(),
        calls: calls
            .into_iter()
            .map(|c| RecentCall {
                call_id: c.call_id.to_string(),
                user_id: c.user_id.to_string(),
                grant_id: c.grant_id.to_string(),
                model: c.model,
                state: c.state,
                created_at: c.created_at.to_rfc3339(),
                amount: c.amount,
                attempts: c.attempts,
            })
            .collect(),
        errors: errors
            .into_iter()
            .map(|e| Fault {
                call_id: e.call_id.to_string(),
                user_id: e.user_id.to_string(),
                grant_id: e.grant_id.to_string(),
                group_id: e.group_id.to_string(),
                cause: e.cause,
                duration_ms: e.duration_ms,
                at: e.observed_at.to_rfc3339(),
                resolved: e.resolved_at.is_some(),
            })
            .collect(),
    }))
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AlertRule {
    id: Option<String>,
    revision: Option<String>,
    group_id: String,
    threshold: i32,
    muted_until: Option<String>,
}
#[derive(Serialize, ToSchema)]
pub struct AlertEvent {
    id: String,
    rule_id: String,
    group_id: String,
    at: String,
    failures: i64,
    resolved: bool,
}
#[derive(Serialize, ToSchema)]
pub struct Alerts {
    rules: Vec<AlertRule>,
    events: Vec<AlertEvent>,
}
#[utoipa::path(get,path="/api/v2/admin/alerts",operation_id="listAlerts",
 responses((status=200,body=Alerts),(status="default",body=ErrorEnvelope)))]
pub async fn alerts(
    State(Monitoring(monitoring)): State<Monitoring>,
    Admin(_): Admin,
) -> Result<Json<Alerts>> {
    let (rules, events) = monitoring.alerts().await?;
    Ok(Json(Alerts {
        rules: rules
            .into_iter()
            .map(|r| AlertRule {
                id: Some(r.id.to_string()),
                revision: Some(r.revision.to_string()),
                group_id: r.group_id.to_string(),
                threshold: r.threshold,
                muted_until: r.muted_until.map(|t| t.to_rfc3339()),
            })
            .collect(),
        events: events
            .into_iter()
            .map(|e| AlertEvent {
                id: e.id.to_string(),
                rule_id: e.rule_id.to_string(),
                group_id: e.group_id.to_string(),
                at: e.bucket.to_rfc3339(),
                failures: e.failures,
                resolved: e.resolved_at.is_some(),
            })
            .collect(),
    }))
}
#[utoipa::path(put,path="/api/v2/admin/alerts",operation_id="setAlert",request_body=AlertRule,params(("Idempotency-Key"=String,Header)),
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set(
    State(SignalCommands(signals)): State<SignalCommands>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(rule): Json<AlertRule>,
) -> Result<StatusCode> {
    if rule.id.is_some() != rule.revision.is_some() {
        return Err(ErrorCode::InvalidInput);
    }
    let target = rule.id.as_deref().map(id).transpose()?;
    let cmd = command(&actor, &headers, "alert_rule", target, &rule)?;
    signals
        .set_rule(
            cmd,
            storage::pg::signals::Rule {
                id: target.unwrap_or_default(),
                revision: rule
                    .revision
                    .as_deref()
                    .map(id)
                    .transpose()?
                    .unwrap_or_default(),
                group_id: id(&rule.group_id)?,
                threshold: rule.threshold,
                muted_until: rule.muted_until.as_deref().map(instant).transpose()?,
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertAction {
    ResolveAlert,
    ResolveError,
    DeleteRule,
}
#[utoipa::path(post,path="/api/v2/admin/alerts/{id}",operation_id="acknowledgeAlert",request_body=AlertAction,params(("id"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn acknowledge(
    State(SignalCommands(signals)): State<SignalCommands>,
    Admin(actor): Admin,
    Path(target): Path<i64>,
    headers: HeaderMap,
    Json(action): Json<AlertAction>,
) -> Result<StatusCode> {
    let kind = match action {
        AlertAction::ResolveAlert => "resolve_alert",
        AlertAction::ResolveError => "resolve_error",
        AlertAction::DeleteRule => "delete_rule",
    };
    let cmd = command(&actor, &headers, kind, Some(target), &action)?;
    signals.acknowledge(cmd).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct UserFailure {
    call_id: String,
    at: String,
    duration_ms: i32,
    category: String,
}

#[utoipa::path(get,path="/api/v2/me/errors",operation_id="userFailures",
    responses((status=200,body=[UserFailure]),(status="default",body=ErrorEnvelope)))]
pub async fn failures(
    State(UserSignals(signals)): State<UserSignals>,
    User(actor): User,
) -> Result<Json<Vec<UserFailure>>> {
    let rows = signals.user_failures(actor.id.try_into()?, None).await?;
    Ok(Json(rows.into_iter().map(UserFailure::from).collect()))
}

#[utoipa::path(get,path="/api/v2/me/errors/{id}",operation_id="myFailure",params(("id"=String,Path)),
    responses((status=200,body=UserFailure),(status="default",body=ErrorEnvelope)))]
pub async fn failure(
    State(UserSignals(signals)): State<UserSignals>,
    User(actor): User,
    Path(key): Path<i64>,
) -> Result<Json<UserFailure>> {
    let row = signals
        .user_failures(
            actor.id.try_into()?,
            Some(key.try_into().map_err(|_| ErrorCode::NotFound)?),
        )
        .await?
        .pop()
        .ok_or(crate::http::dto::ErrorCode::NotFound)?;
    Ok(Json(row.into()))
}
impl From<storage::pg::signals::UserFailure> for UserFailure {
    fn from(row: storage::pg::signals::UserFailure) -> Self {
        Self {
            call_id: row.call_id.to_string(),
            at: row.observed_at.to_rfc3339(),
            duration_ms: row.duration_ms,
            category: row.category,
        }
    }
}
