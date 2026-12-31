use crate::http::{common::*, dto::ErrorCode};
use axum::{
    Router,
    routing::{get, put},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::Value;

pub fn routes() -> Router<Services> {
    Router::new()
        .route("/me/organizations", get(organizations))
        .route("/me/notifications", get(list).post(verify))
        .route("/me/notifications/{id}", put(change).delete(remove))
        .route("/notifications/unsubscribe", get(confirm).post(unsubscribe))
}
async fn organizations(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let organizations = app.presence.organizations(actor.id).await?;
    let complete = !organizations.is_empty()
        && app
            .presence
            .can_complete_email(&session_digest(&h)?, actor.id)
            .await?;
    Ok(Json(
        serde_json::json!({"organizations":organizations,"complete_email":complete}),
    ))
}
async fn list(State(app): State<Services>, User(actor): User) -> Result<Json<Vec<Value>>> {
    Ok(Json(app.presence.mailboxes(actor.id).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Verification {
    address: String,
    code: Option<String>,
}
async fn verify(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Json(b): Json<Verification>,
) -> Result<StatusCode> {
    let mailer = app
        .integrations()
        .and_then(|c| c.email.as_ref())
        .ok_or(ErrorCode::Unsatisfied)?;
    let address = mailer
        .address(&b.address)
        .filter(|s| mailer.accepts_domain(s))
        .ok_or(ErrorCode::InvalidInput)?;
    if let Some(code) = b.code {
        app.presence
            .verify_mailbox(actor.id, &address, &digest(format!("{}/{code}", actor.id)))
            .await?;
    } else {
        app.waiting.throttle_subject("mailbox", actor.id, 5).await?;
        super::accounts::queue(
            &app,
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
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
    Json(enabled): Json<bool>,
) -> Result<StatusCode> {
    app.presence
        .change_mailbox(actor.id, id, Some(enabled))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn remove(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    app.presence.change_mailbox(actor.id, id, None).await?;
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
    State(app): State<Services>,
    Query(link): Query<Link>,
) -> Result<&'static str> {
    let mut proof = URL_SAFE_NO_PAD
        .decode(link.proof)
        .map_err(|_| ErrorCode::InvalidInput)?;
    let bytes = app
        .integrations()
        .ok_or(ErrorCode::Unavailable)?
        .open(b"unsubscribe", &mut proof)?;
    let (id, at) = serde_json::from_slice(bytes).map_err(|_| ErrorCode::InvalidInput)?;
    app.presence.unsubscribe(id, at).await?;
    Ok("已退订")
}
