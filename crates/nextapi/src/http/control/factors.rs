use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope, SessionResult},
};
use serde::{Deserialize, Serialize};
use storage::pg::factors::Factor;
use totp_rs::{Algorithm, Secret, TOTP};
use utoipa::ToSchema;

crate::substate! {
    Verification {
        factors: storage::PgFactors,
        integrations: crate::integrations::Configured,
        waiting: std::sync::Arc<storage::RedisWaitRoom>,
    }
}

crate::substate! {
    Confirmation {
        identity: storage::PgIdentity,
        login_budget: crate::composition::LoginBudget,
        waiting: std::sync::Arc<storage::RedisWaitRoom>,
    }
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, tag = "action", rename_all = "snake_case")]
pub enum FactorAction {
    Enroll { password: String },
    Enable { code: String },
    Disable { code: String },
}
#[derive(Serialize, ToSchema)]
pub struct Enrollment {
    enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    setup: Option<String>,
}

#[utoipa::path(get,path="/api/v2/me/authenticator",operation_id="authenticator",
 responses((status=200,body=Enrollment),(status="default",body=ErrorEnvelope)))]
pub async fn status(
    State(factors): State<storage::PgFactors>,
    User(actor): User,
) -> Result<Json<Enrollment>> {
    Ok(Json(Enrollment {
        enabled: factors.factor(Some(actor.id), None, false).await?.is_some(),
        setup: None,
    }))
}

#[utoipa::path(post,path="/api/v2/me/authenticator",operation_id="configureAuthenticator",request_body=FactorAction,
 responses((status=200,body=Enrollment),(status="default",body=ErrorEnvelope)))]
pub async fn configure(
    State(confirmation): State<Confirmation>,
    State(verification): State<Verification>,
    User(actor): User,
    Json(action): Json<FactorAction>,
) -> Result<Response> {
    let enabled = matches!(action, FactorAction::Enable { .. });
    let setup = match action {
        FactorAction::Enroll { password } => {
            reauthenticate(&confirmation, &actor, password).await?;
            let seed = Secret::generate_secret();
            let sealed = verification
                .integrations
                .as_ref()
                .ok_or(ErrorCode::Unsatisfied)?
                .seal(
                    format!("totp/{}", actor.id).as_bytes(),
                    seed.to_bytes().map_err(|_| ErrorCode::Unavailable)?,
                )?;
            verification
                .factors
                .enroll(actor.id, actor.password_generation, sealed)
                .await?;
            Some(seed.to_encoded().to_string())
        }
        FactorAction::Enable { code } | FactorAction::Disable { code } => {
            let factor = verification
                .factors
                .factor(Some(actor.id), None, enabled)
                .await?
                .ok_or(ErrorCode::Unsatisfied)?;
            consume(&verification, factor, &code, None, !enabled).await?;
            None
        }
    };
    Ok((
        [("cache-control", "no-store")],
        Json(Enrollment { enabled, setup }),
    )
        .into_response())
}

async fn consume(
    verification: &Verification,
    mut factor: Factor,
    code: &str,
    flow: Option<Vec<u8>>,
    disable: bool,
) -> Result<(i64, i64, i64)> {
    verification
        .waiting
        .throttle_subject("totp", factor.user_id, 6)
        .await?;
    let aad = format!("totp/{}", factor.user_id);
    let secret = verification
        .integrations
        .as_ref()
        .ok_or(ErrorCode::Unsatisfied)?
        .open(aad.as_bytes(), &mut factor.sealed)?;
    let totp = TOTP::new(Algorithm::SHA1, 6, 0, 30, secret.to_vec())
        .map_err(|_| ErrorCode::Unavailable)?;
    if code.len() != 6 || !totp.check(code, (factor.step * 30) as u64) {
        return Err(ErrorCode::Unauthenticated);
    }
    Ok(verification
        .factors
        .consume_factor(factor, flow, disable)
        .await?)
}

pub(super) async fn verify(
    verification: &Verification,
    issuer: &super::identity::Issuer,
    flow: String,
    code: String,
) -> Result<Response> {
    let key = digest(flow);
    let factor = verification
        .factors
        .factor(None, Some(&key), false)
        .await?
        .ok_or(ErrorCode::Unauthenticated)?;
    let (user, revision, generation) =
        consume(verification, factor, &code, Some(key), false).await?;
    super::identity::issue(issuer, user, revision, None, Some(generation)).await
}

pub(crate) async fn sensitive(verification: &Verification, user: i64, h: &HeaderMap) -> Result<()> {
    if let Some(factor) = verification.factors.factor(Some(user), None, false).await? {
        let code = h
            .get("x-authenticator-code")
            .and_then(|v| v.to_str().ok())
            .ok_or(ErrorCode::Unauthenticated)?;
        consume(verification, factor, code, None, false).await?;
    }
    Ok(())
}

pub(crate) async fn challenge(
    factors: &storage::PgFactors,
    site_origin: &str,
    user: i64,
    generation: i64,
    browser: bool,
) -> Result<Option<Response>> {
    let flow_id = random_value();
    if factors
        .start_factor(user, generation, digest(&flow_id))
        .await?
    {
        if browser {
            let secure = if site_origin.starts_with("https:") {
                "; Secure"
            } else {
                ""
            };
            let cookie = format!(
                "pending={flow_id}; HttpOnly; SameSite=Strict; Path=/api/v2/sessions/verify; Max-Age=180{secure}"
            );
            return Ok(Some(
                (
                    StatusCode::SEE_OTHER,
                    [
                        ("set-cookie", cookie),
                        ("location", "/auth/callback?step=challenge".into()),
                    ],
                )
                    .into_response(),
            ));
        }
        return Ok(Some(
            (
                StatusCode::CREATED,
                Json(SessionResult::Challenge { flow_id }),
            )
                .into_response(),
        ));
    }
    Ok(None)
}

pub(crate) async fn reauthenticate(
    confirmation: &Confirmation,
    actor: &access::Actor,
    password: String,
) -> Result<()> {
    confirmation
        .waiting
        .throttle_subject("reauth", actor.id, 5)
        .await?;
    let current = confirmation.identity.login(&actor.name).await?;
    if !(12..=256).contains(&password.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    let permit = confirmation
        .login_budget
        .0
        .clone()
        .try_acquire_owned()
        .map_err(|_| ErrorCode::Capacity)?;
    if !tokio::task::spawn_blocking(move || {
        let _permit = permit;
        crate::bootstrap::verify(&password, &current.verifier)
    })
    .await
    .map_err(|_| ErrorCode::Unavailable)?
    {
        return Err(ErrorCode::Unauthenticated);
    }
    Ok(())
}
