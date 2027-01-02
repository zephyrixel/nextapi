use crate::http::{
    error::{Error, ErrorEnvelope},
    session::{User, authenticator_code, cookie, session_digest},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, patch, post},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
type Result<T> = std::result::Result<T, Error>;

use crate::http::Operation;
use crate::http::write::authenticated;
use application::registration::{self, AccountSecurity, Binding, Issuers};
use axum::response::Response;
type Rename = Operation<
    (
        application::write::AuthenticatedWrite,
        String,
        Option<String>,
    ),
    (),
>;
type Bind = Operation<(access::Actor, String, Binding), ()>;
use super::sessions::{self, SessionResult};
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyLogin {
    flow_id: String,
    code: String,
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordChange {
    current_password: String,
    new_password: String,
}
#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    avatar: Option<String>,
    display_name: String,
}
#[utoipa::path(post,path="/api/v2/sessions/verify",operation_id="verifySession",request_body=VerifyLogin,
    responses((status=201,body=SessionResult),(status="default",body=ErrorEnvelope)))]
pub async fn verify_session<S: AccountSecurity>(
    State((security, origin)): State<(S, String)>,
    headers: HeaderMap,
    Json(mut body): Json<VerifyLogin>,
) -> Result<Response> {
    if body.flow_id == "external" && access::session::is_factor_code(&body.code) {
        body.flow_id = cookie(&headers, "pending")?
            .ok_or(Error::Unauthenticated)?
            .to_owned();
    }
    let (actor, value) = security.verify(body.flow_id, body.code).await?;
    Ok(sessions::authenticated(
        actor,
        &value,
        &origin,
        StatusCode::CREATED,
    ))
}
#[utoipa::path(post,path="/api/v2/me/password",operation_id="changePassword",request_body=PasswordChange,params(("X-Authenticator-Code"=Option<String>,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn change_password<S: AccountSecurity>(
    State(op): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(b): Json<PasswordChange>,
) -> Result<StatusCode> {
    op.change_password(
        &actor,
        authenticator_code(&h),
        b.current_password,
        b.new_password,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(delete,path="/api/v2/sessions",operation_id="endAllSessions",
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn end_all<S: AccountSecurity>(
    State(op): State<S>,
    User(actor): User,
) -> Result<StatusCode> {
    op.end_all(&actor).await?;
    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(patch,path="/api/v2/me",operation_id="updateProfile",request_body=Profile,
    params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn update_profile(
    State(profile): State<Rename>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<Profile>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &headers, Some(actor.id), &body)?;
    if !access::registration::valid_profile(&body.display_name, body.avatar.as_deref(), |s| {
        url::Url::parse(s).is_ok()
    }) {
        return Err(Error::InvalidInput);
    }
    profile((cmd, body.display_name.trim().to_owned(), body.avatar)).await?;
    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(delete,path="/api/v2/me/identities/{provider}",operation_id="unlinkIdentity",
    params(("provider"=String,Path),("Idempotency-Key"=String,Header),("X-Authenticator-Code"=Option<String>,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn unlink<S: AccountSecurity>(
    State((op, issuers)): State<(S, Issuers)>,
    User(actor): User,
    headers: HeaderMap,
    Path(provider): Path<String>,
) -> Result<StatusCode> {
    let issuer = registration::issuer(&issuers, &provider)?;
    let cmd = authenticated(&actor, &headers, Some(actor.id), &issuer)?;
    op.unlink(&actor, authenticator_code(&headers), cmd, issuer, &issuers)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, tag = "action", rename_all = "snake_case")]
pub enum BindEmail {
    Request { address: String, password: String },
    Confirm { address: String, code: String },
}
#[utoipa::path(post,path="/api/v2/me/email",operation_id="bindEmail",request_body=BindEmail,
 params(("X-Authenticator-Code"=Option<String>,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn bind(
    State(op): State<Bind>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<BindEmail>,
) -> Result<StatusCode> {
    let (address, action) = match body {
        BindEmail::Request { address, password } => (
            address,
            Binding::Request {
                password,
                session: session_digest(&h)?,
                factor: authenticator_code(&h).map(str::to_owned),
                locale: super::templates::language(&h),
            },
        ),
        BindEmail::Confirm { address, code } => (address, Binding::Confirm { code }),
    };
    op((actor, address, action)).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub fn routes<S: AccountSecurity>(
    security: S,
    profile: Rename,
    binding: Bind,
    origin: String,
    issuers: Issuers,
) -> Router {
    Router::new()
        .route("/me/email", post(bind).with_state(binding))
        .route("/me", patch(update_profile).with_state(profile))
        .route(
            "/me/password",
            post(change_password::<S>).with_state(security.clone()),
        )
        .route(
            "/me/identities/{provider}",
            delete(unlink::<S>).with_state((security.clone(), issuers)),
        )
        .route(
            "/sessions/verify",
            post(verify_session::<S>).with_state((security.clone(), origin)),
        )
        .route("/sessions", delete(end_all::<S>).with_state(security))
}
