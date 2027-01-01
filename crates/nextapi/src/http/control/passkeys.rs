use crate::http::{common::*, dto::ErrorCode};
use axum::{
    Router,
    routing::{delete, get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use storage::pg::presence::{Ceremony, Device};
use webauthn_rs::prelude::*;

pub fn routes(
    db: &storage::PgPools,
    origin: String,
    verification: super::factors::Verification,
    issuer: super::identity::Issuer,
    integrations: crate::integrations::Configured,
    waiting: std::sync::Arc<storage::RedisWaitRoom>,
) -> Router {
    Router::new()
        .route(
            "/me/passkeys",
            get(list).with_state((origin.clone(), db.presence())),
        )
        .route(
            "/me/passkeys/register",
            post(register).with_state((verification.clone(), origin.clone(), db.presence())),
        )
        .route(
            "/me/passkeys/finish",
            post(enroll).with_state((origin.clone(), db.presence())),
        )
        .route(
            "/me/passkeys/{id}",
            put(rename)
                .with_state(db.presence())
                .merge(delete(remove).with_state((verification.clone(), db.presence()))),
        )
        .route(
            "/passkeys/login",
            post(login).with_state((
                origin.clone(),
                db.presence(),
                db.identity(),
                integrations.clone(),
                waiting.clone(),
            )),
        )
        .route(
            "/passkeys/finish",
            post(authenticate).with_state((db.presence(), db.factors(), issuer.clone())),
        )
}
fn site(site_origin: &str) -> Result<(Webauthn, String)> {
    let origin = url::Url::parse(site_origin).map_err(|_| ErrorCode::Unavailable)?;
    let rp = origin.domain().ok_or(ErrorCode::Unsatisfied)?;
    if origin.scheme() != "https" && rp != "localhost" {
        return Err(ErrorCode::Unsatisfied);
    }
    let auth = WebauthnBuilder::new(rp, &origin)
        .and_then(|b| b.build())
        .map_err(|_| ErrorCode::Unsatisfied)?;
    Ok((auth, rp.into()))
}
async fn list(
    State((site_origin, presence)): State<(String, storage::PgPresence)>,
    User(actor): User,
) -> Result<Json<Vec<Value>>> {
    let (_, rp) = site(&site_origin)?;
    Ok(Json(presence.devices(actor.id).await?.into_iter().map(|d|json!({"id":d.id.to_string(),"name":d.name,"rp":d.rp,"matches_site":d.rp==rp,"used_at":d.used_at})).collect()))
}
async fn devices(
    presence: &storage::PgPresence,
    user: i64,
    rp: &str,
) -> Result<Vec<(Device, Passkey)>> {
    presence
        .devices(user)
        .await?
        .into_iter()
        .filter(|d| d.rp == rp)
        .map(|d| {
            let key = serde_json::from_value(d.public_data.clone())
                .map_err(|_| ErrorCode::Unavailable)?;
            Ok((d, key))
        })
        .collect()
}
async fn register(
    State((verification, site_origin, presence)): State<(
        super::factors::Verification,
        String,
        storage::PgPresence,
    )>,
    User(actor): User,
    h: HeaderMap,
) -> Result<Json<Value>> {
    super::factors::sensitive(&verification, actor.id, &h).await?;
    let (auth, rp) = site(&site_origin)?;
    let handle = presence
        .passkey_handle(actor.id, &rand::random::<[u8; 16]>())
        .await?;
    let exclude = devices(&presence, actor.id, &rp)
        .await?
        .into_iter()
        .map(|(_, k)| k.cred_id().clone())
        .collect();
    let (options, state) = auth
        .start_passkey_registration(
            Uuid::from_slice(&handle).map_err(|_| ErrorCode::Unavailable)?,
            &actor.name,
            &actor.name,
            Some(exclude),
        )
        .map_err(|_| ErrorCode::Unavailable)?;
    let flow = random_value();
    presence
        .start_ceremony(
            &digest(&flow),
            &site_origin,
            Some(&session_digest(&h)?),
            Ceremony {
                user_id: actor.id,
                generation: actor.password_generation,
                revision: actor.revision,
                state: json!(state),
            },
        )
        .await?;
    Ok(Json(json!({"flow":flow,"options":options})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enrollment {
    flow: String,
    name: String,
    credential: RegisterPublicKeyCredential,
}
async fn enroll(
    State((site_origin, presence)): State<(String, storage::PgPresence)>,
    User(actor): User,
    h: HeaderMap,
    Json(b): Json<Enrollment>,
) -> Result<StatusCode> {
    let c = presence
        .take_ceremony(&digest(b.flow), &site_origin, Some(&session_digest(&h)?))
        .await?;
    if c.user_id != actor.id {
        return Err(ErrorCode::Forbidden);
    }
    let (auth, rp) = site(&site_origin)?;
    let state = serde_json::from_value(c.state).map_err(|_| ErrorCode::Unavailable)?;
    let key = auth
        .finish_passkey_registration(&b.credential, &state)
        .map_err(|_| ErrorCode::Forbidden)?;
    presence
        .register_device(
            actor.id,
            &session_digest(&h)?,
            &rp,
            &text(b.name)?,
            key.cred_id().as_ref(),
            json!(key),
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
async fn login(
    State((site_origin, presence, identity, integrations, waiting)): State<(
        String,
        storage::PgPresence,
        storage::PgIdentity,
        crate::integrations::Configured,
        std::sync::Arc<storage::RedisWaitRoom>,
    )>,
    Json(b): Json<Login>,
) -> Result<Json<Value>> {
    if let Some(cfg) = integrations.as_ref() {
        cfg.publication.check(b.terms_revision.as_deref())?;
    }
    let user = identity.login(&b.name).await?;
    waiting.throttle_subject("passkey", user.id, 20).await?;
    let (auth, rp) = site(&site_origin)?;
    let keys: Vec<_> = devices(&presence, user.id, &rp)
        .await?
        .into_iter()
        .map(|(_, k)| k)
        .collect();
    if keys.is_empty() {
        return Err(ErrorCode::Unauthenticated);
    }
    let (options, state) = auth
        .start_passkey_authentication(&keys)
        .map_err(|_| ErrorCode::Unauthenticated)?;
    let flow = random_value();
    presence
        .start_ceremony(
            &digest(&flow),
            &site_origin,
            None,
            Ceremony {
                user_id: user.id,
                generation: user.password_generation,
                revision: user.revision,
                state: json!([state, b.terms_revision]),
            },
        )
        .await?;
    Ok(Json(json!({"flow":flow,"options":options})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assertion {
    flow: String,
    credential: PublicKeyCredential,
}
async fn authenticate(
    State((presence, factors, issuer)): State<(
        storage::PgPresence,
        storage::PgFactors,
        super::identity::Issuer,
    )>,
    Json(b): Json<Assertion>,
) -> Result<Response> {
    let c = presence
        .take_ceremony(&digest(b.flow), &issuer.origin, None)
        .await?;
    let (auth, rp) = site(&issuer.origin)?;
    let (state, terms): (PasskeyAuthentication, Option<String>) =
        serde_json::from_value(c.state).map_err(|_| ErrorCode::Unavailable)?;
    if let Some(config) = issuer.integrations.as_ref() {
        config.publication.check(terms.as_deref())?;
    }
    let result = auth
        .finish_passkey_authentication(&b.credential, &state)
        .map_err(|_| ErrorCode::Unauthenticated)?;
    let (device, mut key) = devices(&presence, c.user_id, &rp)
        .await?
        .into_iter()
        .find(|(_, k)| k.cred_id() == result.cred_id())
        .ok_or(ErrorCode::Unauthenticated)?;
    if !result.user_verified() || key.update_credential(&result).is_none() {
        return Err(ErrorCode::Unauthenticated);
    }
    presence
        .used_device(
            c.user_id,
            &device,
            b.credential.get_user_unique_id(),
            result.counter(),
            json!(key),
        )
        .await?;
    if let Some(terms) = terms {
        issuer.members.login_consent(c.user_id, &terms).await?;
    }
    if let Some(challenge) =
        super::factors::challenge(&factors, &issuer.origin, c.user_id, c.generation, false).await?
    {
        return Ok(challenge);
    }
    super::identity::issue(&issuer, c.user_id, c.revision, None, Some(c.generation)).await
}
async fn rename(
    State(presence): State<storage::PgPresence>,
    User(actor): User,
    Path(id): Path<i64>,
    Json(name): Json<String>,
) -> Result<StatusCode> {
    presence
        .edit_device(actor.id, id, Some(text(name)?))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn remove(
    State((verification, presence)): State<(super::factors::Verification, storage::PgPresence)>,
    User(actor): User,
    h: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    super::factors::sensitive(&verification, actor.id, &h).await?;
    presence.edit_device(actor.id, id, None).await?;
    Ok(StatusCode::NO_CONTENT)
}
