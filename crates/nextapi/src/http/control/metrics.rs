use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use axum::extract::FromRef;
use axum::extract::ws::{Message, WebSocketUpgrade};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use storage::pg::metrics::Load;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use utoipa::ToSchema;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    group_id: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Snapshot {
    at: String,
    active: i64,
    capacity: i64,
    live_capacity: i64,
    accounts: i64,
    healthy: i64,
    health_percent: Option<i64>,
    users: i64,
    qps: f64,
}

impl From<Load> for Snapshot {
    fn from(s: Load) -> Self {
        Self {
            at: chrono::Utc::now().to_rfc3339(),
            active: s.active,
            capacity: s.capacity,
            live_capacity: s.live_capacity,
            accounts: s.accounts,
            healthy: s.healthy,
            health_percent: (100 * s.healthy).checked_div(s.accounts),
            users: s.users,
            qps: s.qps,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct History {
    at: String,
    active: i64,
    capacity: i64,
    healthy: i64,
    accounts: i64,
}
#[derive(Serialize, ToSchema)]
pub struct Distribution {
    platform: String,
    model: String,
    requests: i64,
    failed: i64,
    under_100_ms: i64,
    from_100_to_500_ms: i64,
    from_500_to_2000_ms: i64,
    at_least_2000_ms: i64,
    pending: i64,
    tokens: Option<i64>,
    cost: Option<String>,
    cache_written: Option<i64>,
}
#[derive(Serialize, ToSchema)]
pub struct Metrics {
    current: Snapshot,
    history: Vec<History>,
    models: Vec<Distribution>,
}

pub struct RealtimeModels(Vec<(String, String)>);

impl FromRef<Services> for RealtimeModels {
    fn from_ref(app: &Services) -> Self {
        let mut aliases = Vec::new();
        if let Some(cfg) = crate::integrations::Configured::from_ref(app).as_ref() {
            for (name, client) in cfg.upstream.oauth.iter() {
                for model in client.models().keys() {
                    if client.route(model, "realtime").is_some() {
                        aliases.push((name.clone(), model.clone()));
                    }
                }
            }
        }
        Self(aliases)
    }
}

pub struct LiveMetrics {
    origin: Option<String>,
    identity: storage::PgIdentity,
    budget: Arc<Semaphore>,
    shutdown: CancellationToken,
}

impl FromRef<Services> for LiveMetrics {
    fn from_ref(app: &Services) -> Self {
        Self {
            origin: crate::integrations::Configured::from_ref(app)
                .as_ref()
                .map(|c| c.origin.clone()),
            identity: FromRef::from_ref(app),
            budget: crate::composition::AdmissionBudget::from_ref(app).0,
            shutdown: FromRef::from_ref(app),
        }
    }
}

#[utoipa::path(get,path="/api/v2/admin/metrics",operation_id="operatingMetrics",params(("group_id"=Option<String>,Query)),
    responses((status=200,body=Metrics),(status="default",body=ErrorEnvelope)))]
pub async fn metrics(
    State(monitoring): State<storage::PgMonitoring>,
    Admin(_): Admin,
    Query(query): Query<Scope>,
    State(RealtimeModels(realtime)): State<RealtimeModels>,
) -> Result<Json<Metrics>> {
    let group = query.group_id.as_deref().map(typed_id).transpose()?;
    let (load, history, models) = tokio::try_join!(
        monitoring.load(group, &realtime),
        monitoring.samples(group),
        monitoring.distribution(group)
    )?;
    Ok(Json(Metrics {
        current: load.into(),
        history: history
            .into_iter()
            .map(|s| History {
                at: s.bucket.to_rfc3339(),
                active: s.active,
                capacity: s.capacity,
                healthy: s.healthy,
                accounts: s.accounts,
            })
            .collect(),
        models: models
            .into_iter()
            .map(|s| Distribution {
                platform: s.platform,
                model: s.model,
                requests: s.requests,
                failed: s.failed,
                under_100_ms: s.under_100,
                from_100_to_500_ms: s.under_500,
                from_500_to_2000_ms: s.under_2000,
                at_least_2000_ms: s.longer,
                pending: s.pending,
                tokens: s.tokens,
                cost: s.cost,
                cache_written: s.writes,
            })
            .collect(),
    }))
}

pub async fn live(
    State(monitoring): State<storage::PgMonitoring>,
    Admin(actor): Admin,
    h: HeaderMap,
    Query(query): Query<Scope>,
    State(RealtimeModels(realtime)): State<RealtimeModels>,
    State(live): State<LiveMetrics>,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    use tokio::time::{Duration, timeout};
    if h.get("origin").and_then(|v| v.to_str().ok()) != live.origin.as_deref() {
        return Err(ErrorCode::Forbidden);
    }
    let digest = session_digest(&h)?;
    let group = query.group_id.as_deref().map(typed_id).transpose()?;
    let slot = live
        .budget
        .try_acquire_owned()
        .map_err(|_| ErrorCode::Capacity)?;
    Ok(ws.max_message_size(1024).on_upgrade(move |mut socket|async move{
        let _permit=slot;
        let mut timer=tokio::time::interval(Duration::from_secs(2));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop{
            tokio::select!{
                _=live.shutdown.cancelled()=>break,
                frame=socket.recv()=>if !matches!(frame,Some(Ok(Message::Ping(_)|Message::Pong(_)))){break},
                _=timer.tick()=>{
                    if !live.identity.load(&digest).await.is_ok_and(|v|v.admin && v.id==actor.id && v.revision==actor.revision){break}
                    let Ok(load)=monitoring.load(group, &realtime).await else{break};
                    let Ok(json)=serde_json::to_string(&Snapshot::from(load)) else{break};
                    if !matches!(timeout(Duration::from_secs(2),socket.send(Message::Text(json.into()))).await,Ok(Ok(()))){break}
                }
            }
        }
    }))
}

#[utoipa::path(delete,path="/api/v2/admin/alerts/{id}",operation_id="removeAlertRule",
    params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn disable(
    State(policy): State<storage::PgMetrics>,
    Admin(actor): Admin,
    Path(key): Path<i64>,
    h: HeaderMap,
) -> Result<StatusCode> {
    let cmd = command(&actor, &h, "remove_alert", Some(key), &())?;
    policy.disable_rule(cmd, revision(&h)?).await?;
    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(put,path="/api/v2/admin/error-visibility",operation_id="showFailures",request_body=bool,
    params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn visibility(
    State(policy): State<storage::PgMetrics>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(show): Json<bool>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &h, "error_visibility", None, &show)?;
    policy.show_failures(cmd, show).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventFilter {
    source: Option<String>,
    before: Option<String>,
}
#[derive(Serialize, ToSchema)]
pub struct SystemEvent {
    at: String,
    source: String,
    event: String,
    resource: String,
}
#[derive(Serialize, ToSchema)]
pub struct SystemEvents {
    last_sample: Option<String>,
    writer_fresh: Option<bool>,
    items: Vec<SystemEvent>,
}

#[utoipa::path(get,path="/api/v2/admin/system-events",operation_id="systemEvents",
 params(("source"=Option<String>,Query),("before"=Option<String>,Query)),
 responses((status=200,body=SystemEvents),(status="default",body=ErrorEnvelope)))]
pub async fn events(
    State(monitoring): State<storage::PgMonitoring>,
    Admin(_): Admin,
    Query(q): Query<EventFilter>,
) -> Result<Json<SystemEvents>> {
    if q.source
        .as_deref()
        .is_some_and(|v| !matches!(v, "gateway" | "probe" | "maintenance"))
    {
        return Err(ErrorCode::InvalidInput);
    }
    let (last, rows) = monitoring
        .system_events(q.source, q.before.as_deref().map(instant).transpose()?)
        .await?;
    Ok(Json(SystemEvents {
        last_sample: last.map(|t| t.to_rfc3339()),
        writer_fresh: last.map(|t| t > chrono::Utc::now() - chrono::Duration::minutes(6)),
        items: rows
            .into_iter()
            .map(|r| SystemEvent {
                at: r.at.to_rfc3339(),
                source: r.source,
                event: r.event,
                resource: r.resource.to_string(),
            })
            .collect(),
    }))
}
