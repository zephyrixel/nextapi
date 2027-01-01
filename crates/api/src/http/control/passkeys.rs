use super::sessions::login_response;
use crate::http::{
    error::Error,
    session::{User, authenticator_code, digest, session_digest},
};
use application::{
    factors::Sensitive,
    passkeys::{Flow, Passkeys, device_name},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post, put},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, Error>;

pub fn routes<P, V>(passkeys: P, origin: String, verify: V) -> Router
where
    P: Passkeys,
    P::Registration: DeserializeOwned,
    P::Assertion: DeserializeOwned,
    V: Sensitive,
{
    Router::new()
        .route("/me/passkeys", get(list::<P>).with_state(passkeys.clone()))
        .route(
            "/me/passkeys/register",
            post(register::<P, V>).with_state((passkeys.clone(), verify.clone())),
        )
        .route(
            "/me/passkeys/finish",
            post(enroll::<P>).with_state(passkeys.clone()),
        )
        .route(
            "/me/passkeys/{id}",
            put(rename::<P>).with_state(passkeys.clone()).merge(
                axum::routing::delete(remove::<P, V>).with_state((passkeys.clone(), verify)),
            ),
        )
        .route(
            "/passkeys/login",
            post(login::<P>).with_state(passkeys.clone()),
        )
        .route(
            "/passkeys/finish",
            post(authenticate::<P>).with_state((passkeys, origin)),
        )
}

async fn list<P: Passkeys>(
    State(passkeys): State<P>,
    User(actor): User,
) -> Result<Json<Vec<Value>>> {
    let (rp, devices) = passkeys.devices(actor.id).await?;
    Ok(Json(
        devices
            .into_iter()
            .map(|device| {
                json!({
                    "id": device.id.to_string(),
                    "name": device.name,
                    "rp": device.rp,
                    "matches_site": device.rp == rp,
                    "used_at": device.used_at,
                })
            })
            .collect(),
    ))
}

async fn register<P, V>(
    State((passkeys, verify)): State<(P, V)>,
    User(actor): User,
    headers: HeaderMap,
) -> Result<Json<Value>>
where
    P: Passkeys,
    V: Sensitive,
{
    verify
        .sensitive(actor.id, authenticator_code(&headers))
        .await?;
    Ok(flow(
        passkeys.register(&actor, session_digest(&headers)?).await?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enrollment<C> {
    flow: String,
    name: String,
    credential: C,
}

async fn enroll<P>(
    State(passkeys): State<P>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<Enrollment<P::Registration>>,
) -> Result<StatusCode>
where
    P: Passkeys,
    P::Registration: DeserializeOwned,
{
    passkeys
        .enroll(
            &actor,
            session_digest(&headers)?,
            digest(body.flow),
            body.name,
            body.credential,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    name: String,
    terms_revision: Option<String>,
}

async fn login<P: Passkeys>(
    State(passkeys): State<P>,
    Json(body): Json<Login>,
) -> Result<Json<Value>> {
    Ok(flow(passkeys.login(body.name, body.terms_revision).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assertion<C> {
    flow: String,
    credential: C,
}

async fn authenticate<P>(
    State((passkeys, origin)): State<(P, String)>,
    Json(body): Json<Assertion<P::Assertion>>,
) -> Result<Response>
where
    P: Passkeys,
    P::Assertion: DeserializeOwned,
{
    let outcome = passkeys
        .authenticate(digest(body.flow), body.credential)
        .await?;
    Ok(login_response(outcome, &origin))
}

async fn rename<P: Passkeys>(
    State(passkeys): State<P>,
    User(actor): User,
    Path(id): Path<i64>,
    Json(name): Json<String>,
) -> Result<StatusCode> {
    passkeys
        .edit(actor.id, id, Some(device_name(name)?))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove<P, V>(
    State((passkeys, verify)): State<(P, V)>,
    User(actor): User,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode>
where
    P: Passkeys,
    V: Sensitive,
{
    verify
        .sensitive(actor.id, authenticator_code(&headers))
        .await?;
    passkeys.edit(actor.id, id, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn flow(flow: Flow) -> Json<Value> {
    Json(json!({"flow": flow.id, "options": flow.options}))
}
