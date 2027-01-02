use crate::http::{
    dto::datetime,
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{Admin, User},
    write::{authenticated, existing, id, revision, typed_id},
};
use application::{
    monitoring::Settings,
    signals::{AlertAction as Change, AlertCommands, Monitoring, RuleChange, UserSignals},
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, ToSchema)]
pub struct Notice {
    pub id: String,
    pub call_id: String,
    pub kind: String,
    pub created_at: String,
}

#[utoipa::path(get,path="/api/v2/notices",operation_id="listNotices", tag="finance",
 responses((status=200,body=Page<Notice>),(status="default",body=ErrorEnvelope)))]
pub async fn notices<S: UserSignals>(
    State(signals): State<S>,
    User(actor): User,
) -> Result<Json<Page<Notice>>> {
    Ok(Json(
        signals
            .notices(actor.id.try_into()?)
            .await?
            .into_iter()
            .map(|n| Notice {
                id: n.id.to_string(),
                call_id: n.call_id.to_string(),
                kind: n.kind,
                created_at: n.created_at.to_rfc3339(),
            })
            .collect(),
    ))
}

#[derive(Serialize, ToSchema)]
pub struct InboxItem {
    id: String,
    kind: String,
    resource_id: String,
    created_at: String,
}
#[utoipa::path(get,path="/api/v2/inbox",tag="signals",operation_id="inbox",
 responses((status=200,body=[InboxItem]),(status="default",body=ErrorEnvelope)))]
pub async fn inbox<S: UserSignals>(
    State(signals): State<S>,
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
#[utoipa::path(get,path="/api/v2/availability",tag="signals",operation_id="availability",
 responses((status=200,body=[AvailabilityView]),(status="default",body=ErrorEnvelope)))]
pub async fn availability<S: UserSignals>(
    State(signals): State<S>,
    User(actor): User,
) -> Result<Json<Vec<AvailabilityView>>> {
    let observed_at = chrono::Utc::now();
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
                stale: s.stale(observed_at),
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
#[utoipa::path(get,path="/api/v2/admin/traffic",tag="signals",operation_id="traffic",params(TrafficQuery),
 responses((status=200,body=TrafficView),(status="default",body=ErrorEnvelope)))]
pub async fn traffic<S: Monitoring>(
    State(monitoring): State<S>,
    Admin(_): Admin,
    Query(q): Query<TrafficQuery>,
) -> Result<Json<TrafficView>> {
    let as_of = crate::http::page::timestamp(crate::http::page::watermark());
    let report = monitoring
        .traffic(
            q.group_id.as_deref().map(typed_id).transpose()?,
            q.user_id.as_deref().map(typed_id).transpose()?,
            q.grant_id.as_deref().map(typed_id).transpose()?,
        )
        .await?;
    Ok(Json(TrafficView {
        as_of,
        total: report.total,
        charged: report.charged,
        hours: report
            .hours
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
        calls: report
            .calls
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
        errors: report
            .faults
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
#[utoipa::path(get,path="/api/v2/admin/alerts",tag="signals",operation_id="listAlerts",
 responses((status=200,body=Alerts),(status="default",body=ErrorEnvelope)))]
pub async fn alerts<S: Monitoring>(
    State(monitoring): State<S>,
    Admin(_): Admin,
) -> Result<Json<Alerts>> {
    let report = monitoring.alerts().await?;
    Ok(Json(Alerts {
        rules: report
            .rules
            .into_iter()
            .map(|r| AlertRule {
                id: Some(r.id.to_string()),
                revision: Some(r.revision.to_string()),
                group_id: r.group_id.to_string(),
                threshold: r.threshold,
                muted_until: r.muted_until.map(|t| t.to_rfc3339()),
            })
            .collect(),
        events: report
            .events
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
#[utoipa::path(put,path="/api/v2/admin/alerts",tag="signals",operation_id="setAlert",request_body=AlertRule,params(("Idempotency-Key"=String,Header)),
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set<S: AlertCommands>(
    State(signals): State<S>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(rule): Json<AlertRule>,
) -> Result<StatusCode> {
    let existing = existing(rule.id.as_deref(), rule.revision.as_deref())?;
    let cmd = authenticated(&actor, &headers, existing.map(|(id, _)| id), &rule)?;
    signals
        .set_rule(
            cmd,
            RuleChange {
                existing,
                group_id: id(&rule.group_id)?,
                threshold: rule.threshold,
                muted_until: rule.muted_until.as_deref().map(datetime).transpose()?,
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
#[utoipa::path(post,path="/api/v2/admin/alerts/{id}",tag="signals",operation_id="acknowledgeAlert",request_body=AlertAction,params(("id"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn acknowledge<S: AlertCommands>(
    State(signals): State<S>,
    Admin(actor): Admin,
    Path(target): Path<i64>,
    headers: HeaderMap,
    Json(action): Json<AlertAction>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &headers, Some(target), &action)?;
    let change = match action {
        AlertAction::ResolveAlert => Change::ResolveAlert,
        AlertAction::ResolveError => Change::ResolveError,
        AlertAction::DeleteRule => Change::DeleteRule,
    };
    signals.acknowledge(cmd, target, change).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct UserFailure {
    call_id: String,
    at: String,
    duration_ms: i32,
    category: String,
}

#[utoipa::path(get,path="/api/v2/me/errors",tag="signals",operation_id="userFailures",
    responses((status=200,body=[UserFailure]),(status="default",body=ErrorEnvelope)))]
pub async fn failures<S: UserSignals>(
    State(signals): State<S>,
    User(actor): User,
) -> Result<Json<Vec<UserFailure>>> {
    let rows = signals.user_failures(actor.id.try_into()?, None).await?;
    Ok(Json(rows.into_iter().map(UserFailure::from).collect()))
}

#[utoipa::path(get,path="/api/v2/me/errors/{id}",tag="signals",operation_id="myFailure",params(("id"=String,Path)),
    responses((status=200,body=UserFailure),(status="default",body=ErrorEnvelope)))]
pub async fn failure<S: UserSignals>(
    State(signals): State<S>,
    User(actor): User,
    Path(key): Path<i64>,
) -> Result<Json<UserFailure>> {
    let row = signals
        .user_failures(
            actor.id.try_into()?,
            Some(key.try_into().map_err(|_| Error::NotFound)?),
        )
        .await?
        .pop()
        .ok_or(Error::NotFound)?;
    Ok(Json(row.into()))
}
impl From<application::signals::UserFailure> for UserFailure {
    fn from(row: application::signals::UserFailure) -> Self {
        Self {
            call_id: row.call_id.to_string(),
            at: row.observed_at.to_rfc3339(),
            duration_ms: row.duration_ms,
            category: row.category,
        }
    }
}
#[utoipa::path(delete,path="/api/v2/admin/alerts/{id}",tag="metrics",operation_id="removeAlertRule",
    params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn disable<P: Settings>(
    State(policy): State<P>,
    Admin(actor): Admin,
    Path(key): Path<i64>,
    h: HeaderMap,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &h, Some(key), &())?;
    policy.disable_rule(cmd, key, revision(&h)?).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub fn routes<U, M, A, P>(user: U, monitoring: M, alerts: A, settings: P) -> Router
where
    U: UserSignals,
    M: Monitoring,
    A: AlertCommands,
    P: Settings,
{
    Router::new()
        .route("/notices", get(notices::<U>).with_state(user.clone()))
        .route("/inbox", get(inbox::<U>).with_state(user.clone()))
        .route(
            "/availability",
            get(availability::<U>).with_state(user.clone()),
        )
        .route("/me/errors", get(failures::<U>).with_state(user.clone()))
        .route("/me/errors/{id}", get(failure::<U>).with_state(user))
        .route(
            "/admin/traffic",
            get(traffic::<M>).with_state(monitoring.clone()),
        )
        .route(
            "/admin/alerts",
            get(self::alerts::<M>)
                .with_state(monitoring)
                .merge(put(set::<A>).with_state(alerts.clone())),
        )
        .route(
            "/admin/alerts/{id}",
            post(acknowledge::<A>)
                .with_state(alerts)
                .merge(axum::routing::delete(disable::<P>).with_state(settings)),
        )
}
