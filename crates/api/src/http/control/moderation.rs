use crate::http::{
    dto::parse_instant,
    error::{Error, ErrorEnvelope},
    session::User,
    write::{authenticated, canonical_revision, id, text, typed_id},
};
use application::moderation::{Detector, Inspection, Publication, Reviews};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::{get, post, put},
};
use gateway::moderation::{Configuration, EventSelection, Mode, Policy, RecordedEvent, Review};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ModerationPolicy {
    group_id: String,
    revision: String,
    mode: String,
    detector: Option<String>,
    model: Option<String>,
    threshold: i32,
    sample_bps: i32,
    recent_turns: i32,
    excluded: Vec<String>,
    strikes: i32,
    ban_minutes: i32,
    session_minutes: i32,
    retention_days: i32,
    scan_images: bool,
    notify: bool,
    keyword_count: i32,
}

impl ModerationPolicy {
    fn new(revision: i64, config: Configuration) -> Self {
        let p = config.policy;
        Self {
            group_id: p.group.get().to_string(),
            revision: revision.to_string(),
            mode: p.mode.as_str().into(),
            detector: config.detector,
            model: config.model,
            threshold: p.threshold,
            sample_bps: p.sample_bps,
            recent_turns: config.recent_turns,
            excluded: p.excluded.into_iter().map(|id| id.to_string()).collect(),
            strikes: config.strikes,
            ban_minutes: config.ban_minutes,
            session_minutes: config.session_minutes,
            retention_days: config.retention_days,
            scan_images: p.scan_images,
            notify: config.notify,
            keyword_count: config.keyword_count,
        }
    }

    fn into_config(self) -> Result<(Option<i64>, Configuration)> {
        // A noncanonical revision still fails the locked comparison after the probe.
        let revision = canonical_revision(&self.revision);
        Ok((
            revision,
            Configuration {
                policy: Policy {
                    group: typed_id(&self.group_id)?,
                    mode: Mode::parse(&self.mode).ok_or(Error::InvalidInput)?,
                    threshold: self.threshold,
                    sample_bps: self.sample_bps,
                    excluded: self
                        .excluded
                        .iter()
                        .map(|value| value.parse().map_err(|_| Error::InvalidInput))
                        .collect::<Result<_>>()?,
                    scan_images: self.scan_images,
                },
                detector: self.detector,
                model: self.model,
                recent_turns: self.recent_turns,
                strikes: self.strikes,
                ban_minutes: self.ban_minutes,
                session_minutes: self.session_minutes,
                retention_days: self.retention_days,
                notify: self.notify,
                keyword_count: self.keyword_count,
            },
        ))
    }
}

#[derive(Serialize, ToSchema)]
pub struct ModerationEvent {
    id: String,
    group_id: String,
    user_id: String,
    grant_id: String,
    revision: String,
    call_id: String,
    kind: String,
    outcome: String,
    score: Option<i32>,
    created_at: String,
    expires_at: String,
    reversed: bool,
    session: bool,
}

impl From<RecordedEvent> for ModerationEvent {
    fn from(e: RecordedEvent) -> Self {
        Self {
            id: e.id.to_string(),
            group_id: e.group_id.to_string(),
            user_id: e.user_id.to_string(),
            grant_id: e.grant_id.to_string(),
            revision: e.revision.to_string(),
            call_id: e.call_id.to_string(),
            kind: e.kind,
            outcome: e.outcome,
            score: e.score,
            created_at: e.created_at,
            expires_at: e.expires_at,
            reversed: e.reversed,
            session: e.session,
        }
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EventFilter {
    group_id: String,
    user_id: Option<String>,
    outcome: Option<String>,
    before: Option<String>,
    ids: Vec<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Scanner {
    name: String,
    engine: String,
    models: Vec<String>,
    images: bool,
}
#[derive(Serialize, ToSchema)]
pub struct GuardStatus {
    policy: Option<ModerationPolicy>,
    scanners: Vec<Scanner>,
    available: usize,
}
#[utoipa::path(get,path="/api/v2/admin/moderation/{id}",tag="moderation",operation_id="moderationStatus",params(("id"=String,Path)),
 responses((status=200,body=GuardStatus),(status="default",body=ErrorEnvelope)))]
pub async fn status<S: Inspection>(
    State(inspection): State<S>,
    User(actor): User,
    Path(group): Path<String>,
) -> Result<Json<GuardStatus>> {
    actor.require("moderation")?;
    let status = inspection.status(actor.id, id(&group)?).await?;
    Ok(Json(GuardStatus {
        policy: status
            .policy
            .map(|(revision, config)| ModerationPolicy::new(revision, config)),
        scanners: status
            .scanners
            .into_iter()
            .map(|scanner| Scanner {
                name: scanner.name,
                engine: scanner.engine,
                models: scanner.models,
                images: scanner.images,
            })
            .collect(),
        available: status.available,
    }))
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DetectorProbe {
    name: String,
    model: String,
}
#[utoipa::path(post,path="/api/v2/admin/moderation/test",tag="moderation",operation_id="testDetector",request_body=DetectorProbe,
 responses((status=200,body=i32),(status="default",body=ErrorEnvelope)))]
pub async fn probe<S: Detector>(
    State(detector): State<S>,
    User(actor): User,
    Json(body): Json<DetectorProbe>,
) -> Result<Json<i32>> {
    actor.require("moderation")?;
    Ok(Json(
        detector.check(actor.id, &body.name, &body.model).await?,
    ))
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardUpdate {
    policy: ModerationPolicy,
    replace: Option<Vec<String>>,
    remove: Option<u32>,
}
#[utoipa::path(put,path="/api/v2/admin/moderation",tag="moderation",operation_id="publishModeration",params(("Idempotency-Key"=String,Header)),request_body=GuardUpdate,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn publish<D: Detector>(
    State(detector): State<D>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<GuardUpdate>,
) -> Result<Json<String>> {
    actor.require("moderation")?;
    let cmd = authenticated(&actor, &h, None, &body)?;
    let input = body
        .policy
        .into_config()
        .map(|(expected, config)| Publication {
            expected,
            config,
            replace: body.replace,
            remove: body.remove,
        })
        .map_err(|_| application::write::Failure::Invalid);
    let id = detector.publish(cmd, input).await?;
    Ok(Json(id.to_string()))
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct KeywordPreview {
    group_id: String,
    sample: String,
}
#[utoipa::path(post,path="/api/v2/admin/moderation/preview",tag="moderation",operation_id="previewKeywords",request_body=KeywordPreview,
 responses((status=200,body=[u32]),(status="default",body=ErrorEnvelope)))]
pub async fn preview<S: Inspection>(
    State(inspection): State<S>,
    User(actor): User,
    Json(body): Json<KeywordPreview>,
) -> Result<Json<Vec<u32>>> {
    actor.require("moderation")?;
    if body.sample.len() > gateway::moderation::MAX_PREVIEW_BYTES {
        return Err(Error::InvalidInput);
    }
    let group = id(&body.group_id)?;
    Ok(Json(
        inspection.preview(actor.id, group, &body.sample).await?,
    ))
}
#[utoipa::path(post,path="/api/v2/admin/moderation/events",tag="moderation",operation_id="moderationEvents",request_body=EventFilter,
 responses((status=200,body=[ModerationEvent]),(status="default",body=ErrorEnvelope)))]
pub async fn events<S: Reviews>(
    State(reviews): State<S>,
    User(actor): User,
    Json(q): Json<EventFilter>,
) -> Result<Json<Vec<ModerationEvent>>> {
    actor.require("moderation")?;
    if q.ids.len() > gateway::moderation::MAX_EVENTS {
        return Err(Error::InvalidInput);
    }
    Ok(Json(
        reviews
            .events(EventSelection {
                group: id(&q.group_id)?,
                user: q.user_id.as_deref().map(id).transpose()?,
                outcome: q.outcome,
                before: q.before.as_deref().map(parse_instant).transpose()?,
                ids: q.ids.iter().map(|value| id(value)).collect::<Result<_>>()?,
            })
            .await?
            .into_iter()
            .map(ModerationEvent::from)
            .collect(),
    ))
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewEvents {
    group_id: String,
    action: String,
    events: Vec<String>,
    reason: String,
    minutes: Option<i32>,
}
#[utoipa::path(post,path="/api/v2/admin/moderation/actions",tag="moderation",operation_id="reviewModeration",params(("Idempotency-Key"=String,Header)),request_body=ReviewEvents,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn action<S: Reviews>(
    State(reviews): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(q): Json<ReviewEvents>,
) -> Result<Json<String>> {
    actor.require("moderation")?;
    let cmd = authenticated(&actor, &h, None, &q)?;
    let review = Review::new(
        id(&q.group_id)?,
        q.events
            .iter()
            .map(|value| id(value))
            .collect::<Result<_>>()?,
        &q.action,
        text(q.reason)?,
        q.minutes,
    )
    .ok_or(Error::InvalidInput)?;
    Ok(Json(reviews.review(cmd, review).await?.to_string()))
}

pub fn routes<I: Inspection, D: Detector, V: Reviews>(
    inspection: I,
    detector: D,
    reviews: V,
) -> Router {
    Router::new()
        .route(
            "/admin/moderation/{id}",
            get(status::<I>).with_state(inspection.clone()),
        )
        .route(
            "/admin/moderation",
            put(publish::<D>).with_state(detector.clone()),
        )
        .route(
            "/admin/moderation/test",
            post(probe::<D>).with_state(detector),
        )
        .route(
            "/admin/moderation/preview",
            post(preview::<I>).with_state(inspection),
        )
        .route(
            "/admin/moderation/events",
            post(events::<V>).with_state(reviews.clone()),
        )
        .route(
            "/admin/moderation/actions",
            post(action::<V>).with_state(reviews),
        )
}
