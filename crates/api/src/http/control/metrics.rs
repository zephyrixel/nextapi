use crate::http::{
    dto::datetime,
    error::{Error, ErrorEnvelope},
    session::{Admin, Session, session_digest},
    write::{authenticated, typed_id},
};
use application::monitoring::{Events, Load, Reports, Settings};
use axum::{
    Extension, Json, Router,
    extract::{
        Query, State,
        ws::{Message, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, put},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;
type RealtimeModels = Arc<[(String, String)]>;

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
            health_percent: s.health_percent(),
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

#[derive(Clone)]
pub struct LiveMetrics {
    pub origin: Option<String>,
    pub budget: Arc<Semaphore>,
    pub shutdown: CancellationToken,
    pub tasks: tokio_util::task::TaskTracker,
}

#[utoipa::path(get,path="/api/v2/admin/metrics",tag="metrics",operation_id="operatingMetrics",params(("group_id"=Option<String>,Query)),
    responses((status=200,body=Metrics),(status="default",body=ErrorEnvelope)))]
pub async fn metrics<M: Reports>(
    State((monitoring, realtime)): State<(M, RealtimeModels)>,
    Admin(_): Admin,
    Query(query): Query<Scope>,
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

pub async fn live<M: Reports>(
    State((monitoring, realtime, live)): State<(M, RealtimeModels, LiveMetrics)>,
    Extension(session): Extension<Session>,
    Admin(actor): Admin,
    h: HeaderMap,
    Query(query): Query<Scope>,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    use tokio::time::{Duration, timeout};
    if h.get("origin").and_then(|v| v.to_str().ok()) != live.origin.as_deref() {
        return Err(Error::Forbidden);
    }
    let digest = session_digest(&h)?;
    let group = query.group_id.as_deref().map(typed_id).transpose()?;
    let slot = live
        .budget
        .try_acquire_owned()
        .map_err(|_| Error::Capacity)?;
    let pending = live.tasks.token();
    Ok(ws.max_message_size(1024).on_upgrade(move |mut socket| async move {
        let _pending = pending;
        let _permit = slot;
        let mut timer = tokio::time::interval(Duration::from_secs(2));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _ = live.shutdown.cancelled() => break,
                frame = socket.recv() => {
                    if !matches!(frame, Some(Ok(Message::Ping(_) | Message::Pong(_)))) {
                        break;
                    }
                }
                _ = timer.tick() => {
                    if !session.still_admin(digest.clone(), &actor).await {
                        break;
                    }
                    let Ok(load) = monitoring.load(group, &realtime).await else {
                        break;
                    };
                    let Ok(json) = serde_json::to_string(&Snapshot::from(load)) else {
                        break;
                    };
                    let sent = timeout(Duration::from_secs(2), socket.send(Message::Text(json.into()))).await;
                    if !matches!(sent, Ok(Ok(()))) {
                        break;
                    }
                }
            }
        }
    }))
}

#[utoipa::path(put,path="/api/v2/admin/error-visibility",tag="metrics",operation_id="showFailures",request_body=bool,
    params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn visibility<P: Settings>(
    State(policy): State<P>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(show): Json<bool>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &h, None, &show)?;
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

#[utoipa::path(get,path="/api/v2/admin/system-events",tag="metrics",operation_id="systemEvents",
 params(("source"=Option<String>,Query),("before"=Option<String>,Query)),
 responses((status=200,body=SystemEvents),(status="default",body=ErrorEnvelope)))]
pub async fn events<M: Reports>(
    State(monitoring): State<M>,
    Admin(_): Admin,
    Query(q): Query<EventFilter>,
) -> Result<Json<SystemEvents>> {
    let source = q.source.as_deref().map(Events::source).transpose()?;
    let events = monitoring
        .system_events(source, q.before.as_deref().map(datetime).transpose()?)
        .await?;
    Ok(Json(SystemEvents {
        last_sample: events.last_sample.map(|t| t.to_rfc3339()),
        writer_fresh: events.writer_fresh(Utc::now()),
        items: events
            .items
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

pub fn routes<M: Reports, P: Settings>(
    monitoring: M,
    realtime: Vec<(String, String)>,
    live_metrics: LiveMetrics,
    settings: P,
) -> Router {
    let realtime = RealtimeModels::from(realtime);
    Router::new()
        .route(
            "/admin/metrics",
            get(metrics::<M>).with_state((monitoring.clone(), realtime.clone())),
        )
        .route(
            "/admin/metrics/live",
            get(live::<M>).with_state((monitoring.clone(), realtime, live_metrics)),
        )
        .route(
            "/admin/system-events",
            get(events::<M>).with_state(monitoring),
        )
        .route(
            "/admin/error-visibility",
            put(visibility::<P>).with_state(settings),
        )
}
