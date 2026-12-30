use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
    moderation::{detector, word_context, words},
};
use axum::{
    Router,
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use storage::pg::moderation::*;
use utoipa::ToSchema;

pub fn routes() -> Router<Services> {
    Router::new()
        .route("/admin/moderation/{id}", get(status))
        .route("/admin/moderation", put(publish))
        .route("/admin/moderation/test", post(probe))
        .route("/admin/moderation/preview", post(preview))
        .route("/admin/moderation/events", post(events))
        .route("/admin/moderation/actions", post(action))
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
#[utoipa::path(get,path="/api/v2/admin/moderation/{id}",operation_id="moderationStatus",params(("id"=String,Path)),
 responses((status=200,body=GuardStatus),(status="default",body=ErrorEnvelope)))]
pub async fn status(
    State(app): State<Services>,
    User(actor): User,
    Path(group): Path<String>,
) -> Result<Json<GuardStatus>> {
    actor.require("moderation")?;
    let policy = app
        .store
        .guard(id(&group)?, actor.id, None)
        .await?
        .map(|g| g.policy);
    let scanners = app
        .integrations()
        .into_iter()
        .flat_map(|c| c.detectors.iter())
        .map(|(key, d)| Scanner {
            name: key.clone(),
            engine: d.engine().into(),
            images: d.images(),
            models: d.models().to_vec(),
        })
        .collect();
    Ok(Json(GuardStatus {
        policy,
        scanners,
        available: app.moderation.available_permits(),
    }))
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DetectorProbe {
    name: String,
    model: String,
}
async fn check(app: &Services, actor: i64, name: &str, model: &str) -> Result<i32> {
    app.waiting
        .throttle_subject("moderation_test", actor, 5)
        .await?;
    let _permit = app
        .moderation
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let target = detector(app, name)?;
    let result = target
        .detect(model, "Service availability check", None)
        .await;
    app.store
        .checked_detector(actor, name, result.is_ok())
        .await?;
    result
}
#[utoipa::path(post,path="/api/v2/admin/moderation/test",operation_id="testDetector",request_body=DetectorProbe,
 responses((status=200,body=i32),(status="default",body=ErrorEnvelope)))]
pub async fn probe(
    State(app): State<Services>,
    User(actor): User,
    Json(body): Json<DetectorProbe>,
) -> Result<Json<i32>> {
    actor.require("moderation")?;
    Ok(Json(check(&app, actor.id, &body.name, &body.model).await?))
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardUpdate {
    policy: ModerationPolicy,
    replace: Option<Vec<String>>,
    remove: Option<u32>,
}
#[utoipa::path(put,path="/api/v2/admin/moderation",operation_id="publishModeration",params(("Idempotency-Key"=String,Header)),request_body=GuardUpdate,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn publish(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<GuardUpdate>,
) -> Result<Json<String>> {
    actor.require("moderation")?;
    let cmd = command(actor.id, &h, "moderation", None, &body)?;
    if let Some(result) = app.store.replay(&cmd).await? {
        return Ok(Json(result.to_string()));
    }
    let mut p = body.policy;
    let group = id(&p.group_id)?;
    let excluded = ids(&p.excluded)?;
    if excluded.len() > 100
        || (body.replace.is_some() && body.remove.is_some())
        || p.detector.is_some() != p.model.is_some()
    {
        return Err(ErrorCode::InvalidInput);
    }
    let mut current = app.store.guard(group, actor.id, None).await?;
    let data = if body.replace.is_some() || body.remove.is_some() {
        let mut list = match body.replace {
            Some(list) => list
                .into_iter()
                .map(|v| v.trim().to_lowercase())
                .collect::<Vec<_>>(),
            None => {
                let record = current.as_mut().ok_or(ErrorCode::NotFound)?;
                let mut list = words(&app, group, &mut record.sealed)?;
                let index = body.remove.ok_or(ErrorCode::InvalidInput)? as usize;
                if index >= list.len() {
                    return Err(ErrorCode::NotFound);
                }
                list.remove(index);
                list
            }
        };
        if list.len() > 256 || list.iter().any(|v| v.is_empty() || v.len() > 128) {
            return Err(ErrorCode::InvalidInput);
        }
        list.sort();
        list.dedup();
        p.keyword_count = list.len() as i32;
        if list.is_empty() {
            Some(vec![])
        } else {
            let plain = serde_json::to_vec(&list).map_err(|_| ErrorCode::InvalidInput)?;
            Some(
                app.integrations()
                    .ok_or(ErrorCode::Unavailable)?
                    .seal(word_context(group).as_bytes(), plain)
                    .map_err(|_| ErrorCode::Unavailable)?,
            )
        }
    } else {
        p.keyword_count = current.map_or(0, |g| g.policy.keyword_count);
        None
    };
    if p.mode != "off" {
        if let (Some(name), Some(model)) = (&p.detector, &p.model) {
            if p.scan_images && !detector(&app, name)?.images() {
                return Err(ErrorCode::Unsatisfied);
            }
            check(&app, actor.id, name, model).await?;
        } else if p.keyword_count == 0 || p.scan_images {
            return Err(ErrorCode::InvalidInput);
        }
    }
    Ok(Json(
        app.store
            .publish_guard(cmd, actor.revision, group, p, excluded, data)
            .await?
            .to_string(),
    ))
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct KeywordPreview {
    group_id: String,
    sample: String,
}
#[utoipa::path(post,path="/api/v2/admin/moderation/preview",operation_id="previewKeywords",request_body=KeywordPreview,
 responses((status=200,body=[u32]),(status="default",body=ErrorEnvelope)))]
pub async fn preview(
    State(app): State<Services>,
    User(actor): User,
    Json(body): Json<KeywordPreview>,
) -> Result<Json<Vec<u32>>> {
    actor.require("moderation")?;
    if body.sample.len() > 16384 {
        return Err(ErrorCode::InvalidInput);
    }
    let group = id(&body.group_id)?;
    let mut g = app
        .store
        .guard(group, actor.id, None)
        .await?
        .ok_or(ErrorCode::NotFound)?;
    let sample = body.sample.to_lowercase();
    Ok(Json(
        words(&app, group, &mut g.sealed)?
            .iter()
            .enumerate()
            .filter(|(_, k)| sample.contains(*k))
            .map(|(i, _)| i as u32)
            .collect(),
    ))
}
#[utoipa::path(post,path="/api/v2/admin/moderation/events",operation_id="moderationEvents",request_body=EventFilter,
 responses((status=200,body=[ModerationEvent]),(status="default",body=ErrorEnvelope)))]
pub async fn events(
    State(app): State<Services>,
    User(actor): User,
    Json(q): Json<EventFilter>,
) -> Result<Json<Vec<ModerationEvent>>> {
    actor.require("moderation")?;
    if q.ids.len() > 100 {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(Json(
        app.store
            .moderation_events(EventSelection {
                group: id(&q.group_id)?,
                user: q.user_id.as_deref().map(id).transpose()?,
                outcome: q.outcome,
                before: q.before.as_deref().map(instant).transpose()?,
                ids: ids(&q.ids)?,
            })
            .await?,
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
#[utoipa::path(post,path="/api/v2/admin/moderation/actions",operation_id="reviewModeration",params(("Idempotency-Key"=String,Header)),request_body=ReviewEvents,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn action(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Json(q): Json<ReviewEvents>,
) -> Result<Json<String>> {
    actor.require("moderation")?;
    if q.action == "purge" {
        actor.require("purge_events")?;
    }
    let cmd = command(actor.id, &h, "moderation", None, &q)?;
    if !(1..=100).contains(&q.events.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    let reason = text(q.reason)?;
    if !reason.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(Json(
        app.store
            .moderate_action(
                cmd,
                actor.revision,
                Review {
                    group: id(&q.group_id)?,
                    events: ids(&q.events)?,
                    action: q.action,
                    reason,
                    minutes: q.minutes.unwrap_or(0),
                },
            )
            .await?
            .to_string(),
    ))
}
