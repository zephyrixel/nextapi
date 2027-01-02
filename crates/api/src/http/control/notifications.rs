use super::templates::language;
use crate::http::{
    Operation,
    error::Error,
    session::{User, session_digest},
};
use application::notifications::Presence;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};
type Result<T> = std::result::Result<T, Error>;
type Verify = Operation<(access::Actor, String, Option<String>, &'static str), ()>;
type Unsubscribe = Operation<Vec<u8>, ()>;

pub fn routes<P: Presence>(
    presence: P,
    verification: Verify,
    unsubscribe_op: Unsubscribe,
) -> Router {
    Router::new()
        .route(
            "/me/organizations",
            get(organizations::<P>).with_state(presence.clone()),
        )
        .route(
            "/me/notifications",
            get(list::<P>)
                .with_state(presence.clone())
                .merge(post(verify).with_state(verification)),
        )
        .route(
            "/me/notifications/{id}",
            put(change::<P>).delete(remove::<P>).with_state(presence),
        )
        .route(
            "/notifications/unsubscribe",
            get(confirm).merge(post(unsubscribe).with_state(unsubscribe_op)),
        )
}

async fn organizations<P: Presence>(
    State(presence): State<P>,
    User(actor): User,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let (rows, complete) = presence
        .organizations(actor.id, session_digest(&h)?)
        .await?;
    let organizations:Vec<_>=rows.into_iter().map(|o|json!({"organization":o.organization,"attributes":o.attributes,"synced_at":o.synced_at})).collect();
    Ok(Json(
        json!({"organizations":organizations,"complete_email":complete}),
    ))
}
async fn list<P: Presence>(
    State(presence): State<P>,
    User(actor): User,
) -> Result<Json<Vec<Value>>> {
    Ok(Json(presence.mailboxes(actor.id).await?.into_iter().map(|m|json!({"id":m.id.to_string(),"address":m.address,"enabled":m.enabled,"verified_at":m.verified_at,"unsubscribed":m.unsubscribed})).collect()))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Verification {
    address: String,
    code: Option<String>,
}
async fn verify(
    State(op): State<Verify>,
    User(actor): User,
    h: HeaderMap,
    Json(b): Json<Verification>,
) -> Result<StatusCode> {
    op((actor, b.address, b.code, language(&h))).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn change<P: Presence>(
    State(presence): State<P>,
    User(actor): User,
    Path(id): Path<i64>,
    Json(enabled): Json<bool>,
) -> Result<StatusCode> {
    presence.change_mailbox(actor.id, id, Some(enabled)).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn remove<P: Presence>(
    State(presence): State<P>,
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
    State(op): State<Unsubscribe>,
    Query(link): Query<Link>,
) -> Result<&'static str> {
    let proof = URL_SAFE_NO_PAD
        .decode(link.proof)
        .map_err(|_| Error::InvalidInput)?;
    op(proof).await?;
    Ok("已退订")
}
