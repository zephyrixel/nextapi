use crate::http::{
    Operation,
    dto::datetime as instant,
    error::{Error, ErrorEnvelope},
    session::User,
    write::{authenticated, typed_id},
};
use application::operations as ops;
use axum::{
    Json, Router,
    extract::{Query, State},
    http::HeaderMap,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

type Result<T> = std::result::Result<T, Error>;
type Traffic = Operation<(access::Actor, ops::TrafficFilter), Vec<ops::TrafficBucket>>;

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
pub async fn traffic(
    State(reports): State<Traffic>,
    User(actor): User,
    Query(q): Query<Series>,
) -> Result<Json<Vec<TrafficBucket>>> {
    let filter = ops::TrafficFilter {
        start: instant(&q.from)?,
        end: instant(&q.to)?,
        source: q.source,
        dimension: q.dimension,
        interval: q.interval,
        group: q.group_id.as_deref().map(typed_id).transpose()?,
        users: selection(q.users)?,
        grants: selection(q.grants)?,
        raw: q.raw.unwrap_or(false),
    };
    let rows = reports((actor, filter)).await?;
    Ok(Json(rows.into_iter().map(TrafficBucket::from).collect()))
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

pub fn routes<C: ops::Telemetry>(traffic_reports: Traffic, commands: C) -> Router {
    Router::new()
        .route("/traffic/minutes", get(traffic).with_state(traffic_reports))
        .route(
            "/admin/traffic/rebuild",
            post(rebuild::<C>).with_state(commands),
        )
}
