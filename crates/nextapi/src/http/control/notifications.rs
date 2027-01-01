use crate::http::{common::*, dto::ErrorCode};
use axum::{
    Router,
    routing::{delete, get, post, put},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::Value;

pub fn routes(
    db: &storage::PgPools,
    outbox: super::accounts::Outbox,
    waiting: std::sync::Arc<storage::RedisWaitRoom>,
    integrations: crate::integrations::Configured,
) -> Router {
    Router::new()
        .route(
            "/me/organizations",
            get(organizations).with_state(db.presence()),
        )
        .route(
            "/me/notifications",
            get(list)
                .with_state(db.presence())
                .merge(post(verify).with_state((outbox.clone(), db.presence(), waiting.clone()))),
        )
        .route(
            "/me/notifications/{id}",
            put(change)
                .with_state(db.presence())
                .merge(delete(remove).with_state(db.presence())),
        )
        .route(
            "/notifications/unsubscribe",
            get(confirm).merge(post(unsubscribe).with_state((integrations.clone(), db.presence()))),
        )
}
async fn organizations(
    State(presence): State<storage::PgPresence>,
    User(actor): User,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let organizations = presence.organizations(actor.id).await?;
    let complete = !organizations.is_empty()
        && presence
            .can_complete_email(&session_digest(&h)?, actor.id)
            .await?;
    Ok(Json(
        serde_json::json!({"organizations":organizations,"complete_email":complete}),
    ))
}
async fn list(
    State(presence): State<storage::PgPresence>,
    User(actor): User,
) -> Result<Json<Vec<Value>>> {
    Ok(Json(presence.mailboxes(actor.id).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Verification {
    address: String,
    code: Option<String>,
}
async fn verify(
    State((outbox, presence, waiting)): State<(
        super::accounts::Outbox,
        storage::PgPresence,
        std::sync::Arc<storage::RedisWaitRoom>,
    )>,
    User(actor): User,
    h: HeaderMap,
    Json(b): Json<Verification>,
) -> Result<StatusCode> {
    let mailer = outbox
        .integrations
        .as_ref()
        .and_then(|c| c.email.as_ref())
        .ok_or(ErrorCode::Unsatisfied)?;
    let address = mailer
        .address(&b.address)
        .filter(|s| mailer.accepts_domain(s))
        .ok_or(ErrorCode::InvalidInput)?;
    if let Some(code) = b.code {
        presence
            .verify_mailbox(actor.id, &address, &digest(format!("{}/{code}", actor.id)))
            .await?;
    } else {
        waiting.throttle_subject("mailbox", actor.id, 5).await?;
        super::accounts::queue(
            &outbox,
            "notify",
            &address,
            Some(actor.password_generation),
            &actor.id.to_string(),
            super::templates::language(&h),
        )
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}
async fn change(
    State(presence): State<storage::PgPresence>,
    User(actor): User,
    Path(id): Path<i64>,
    Json(enabled): Json<bool>,
) -> Result<StatusCode> {
    presence.change_mailbox(actor.id, id, Some(enabled)).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn remove(
    State(presence): State<storage::PgPresence>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    presence.change_mailbox(actor.id, id, None).await?;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
struct Link {
    proof: String,
}
async fn confirm() -> axum::response::Html<&'static str> {
    axum::response::Html(
        "<!doctype html><meta charset=utf-8><title>取消订阅</title><form method=post><button>确认退订此邮箱的通知</button></form>",
    )
}
async fn unsubscribe(
    State((integrations, presence)): State<(crate::integrations::Configured, storage::PgPresence)>,
    Query(link): Query<Link>,
) -> Result<&'static str> {
    let mut proof = URL_SAFE_NO_PAD
        .decode(link.proof)
        .map_err(|_| ErrorCode::InvalidInput)?;
    let bytes = integrations
        .as_ref()
        .ok_or(ErrorCode::Unavailable)?
        .upstream
        .open(b"unsubscribe", &mut proof)?;
    let (id, at) = serde_json::from_slice(bytes).map_err(|_| ErrorCode::InvalidInput)?;
    presence.unsubscribe(id, at).await?;
    Ok("已退订")
}
