use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use crate::moderation;
use axum::{
    Router,
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use storage::pg::moderation::*;
use utoipa::ToSchema;

pub fn routes(
    db: &storage::PgPools,
    integrations: crate::integrations::Configured,
    moderation: crate::composition::DetectorLimit,
    detector_probe: crate::moderation::DetectorProbe,
) -> Router {
    Router::new()
        .route(
            "/admin/moderation/{id}",
            get(status).with_state((integrations.clone(), moderation.clone(), db.moderation())),
        )
        .route(
            "/admin/moderation",
            put(publish).with_state((detector_probe.clone(), db.operation_results())),
        )
        .route(
            "/admin/moderation/test",
            post(probe).with_state(detector_probe.clone()),
        )
        .route(
            "/admin/moderation/preview",
            post(preview).with_state((db.moderation(), integrations.clone())),
        )
        .route(
            "/admin/moderation/events",
            post(events).with_state(db.moderation()),
        )
        .route(
            "/admin/moderation/actions",
            post(action).with_state(db.moderation()),
        )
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
    State((integrations, moderation, moderation_store)): State<(
        crate::integrations::Configured,
        crate::composition::DetectorLimit,
        storage::PgModeration,
    )>,
    User(actor): User,
    Path(group): Path<String>,
) -> Result<Json<GuardStatus>> {
    actor.require("moderation")?;
    let policy = moderation_store
        .guard(id(&group)?, actor.id, None)
        .await?
        .map(|g| g.policy);
    let scanners = integrations
        .as_ref()
        .into_iter()
        .flat_map(|c| c.screening.detectors.iter())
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
        available: moderation.0.available_permits(),
    }))
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DetectorProbe {
    name: String,
    model: String,
}
#[utoipa::path(post,path="/api/v2/admin/moderation/test",operation_id="testDetector",request_body=DetectorProbe,
 responses((status=200,body=i32),(status="default",body=ErrorEnvelope)))]
pub async fn probe(
    State(probe): State<crate::moderation::DetectorProbe>,
    User(actor): User,
    Json(body): Json<DetectorProbe>,
) -> Result<Json<i32>> {
    actor.require("moderation")?;
    Ok(Json(
        moderation::check(&probe, actor.id, &body.name, &body.model).await?,
    ))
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
    State((probe, operation_results)): State<(
        crate::moderation::DetectorProbe,
        storage::PgOperationResults,
    )>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<GuardUpdate>,
) -> Result<Json<String>> {
    actor.require("moderation")?;
    let cmd = command(&actor, &h, "moderation", None, &body)?;
    Ok(Json(
        moderation::publish(
            &probe,
            &operation_results,
            &actor,
            cmd,
            body.policy,
            body.replace,
            body.remove,
        )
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
    State((moderation_store, integrations)): State<(
        storage::PgModeration,
        crate::integrations::Configured,
    )>,
    User(actor): User,
    Json(body): Json<KeywordPreview>,
) -> Result<Json<Vec<u32>>> {
    actor.require("moderation")?;
    if body.sample.len() > 16384 {
        return Err(ErrorCode::InvalidInput);
    }
    let group = id(&body.group_id)?;
    Ok(Json(
        moderation::preview(
            &moderation_store,
            &integrations.as_ref().map(|cfg| cfg.screening.clone()),
            actor.id,
            group,
            &body.sample,
        )
        .await?,
    ))
}
#[utoipa::path(post,path="/api/v2/admin/moderation/events",operation_id="moderationEvents",request_body=EventFilter,
 responses((status=200,body=[ModerationEvent]),(status="default",body=ErrorEnvelope)))]
pub async fn events(
    State(moderation_store): State<storage::PgModeration>,
    User(actor): User,
    Json(q): Json<EventFilter>,
) -> Result<Json<Vec<ModerationEvent>>> {
    actor.require("moderation")?;
    if q.ids.len() > 100 {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(Json(
        moderation_store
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
    State(moderation_store): State<storage::PgModeration>,
    User(actor): User,
    h: HeaderMap,
    Json(q): Json<ReviewEvents>,
) -> Result<Json<String>> {
    actor.require("moderation")?;
    let cmd = command(&actor, &h, "moderation", None, &q)?;
    let review = moderation::review(
        id(&q.group_id)?,
        ids(&q.events)?,
        &q.action,
        text(q.reason)?,
        q.minutes,
    )?;
    Ok(Json(
        moderation_store
            .moderate_action(cmd, review)
            .await?
            .to_string(),
    ))
}
