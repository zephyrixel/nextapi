use crate::http::shared::profile::*;
use crate::http::{
    error::{Error, ErrorEnvelope},
    response::tagged,
    session::{User, session_cookie, session_digest},
};
use access::Actor;
use application::login::{Outcome, Password, Sessions};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionRequest {
    pub terms_revision: Option<String>,
    pub name: String,
    pub password: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum SessionResult {
    Challenge { flow_id: String },
    Verify { flow_id: String },
    CompleteProfile { flow_id: String },
    Bind { flow_id: String },
    Authenticated { user: Box<Me> },
}

#[utoipa::path(
    get, path = "/api/v2/me", operation_id = "currentUser", tag = "identity",
    responses(
        (status = 200, body = Me, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn current_user(User(actor): User) -> Response {
    tagged(&actor.revision.to_string(), me(actor))
}

#[utoipa::path(
    post, path = "/api/v2/sessions", operation_id = "createSession", tag = "identity",
    request_body = SessionRequest,
    responses(
        (status = 201, body = SessionResult),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_session<S: Sessions>(
    State((sessions, origin)): State<(S, String)>,
    headers: HeaderMap,
    Json(input): Json<SessionRequest>,
) -> Result<Response> {
    let outcome = sessions
        .password(
            Password {
                name: input.name,
                password: input.password,
                terms_revision: input.terms_revision,
            },
            super::templates::language(&headers),
        )
        .await?;
    Ok(login_response(outcome, &origin))
}

pub(crate) fn login_response(outcome: Outcome, origin: &str) -> Response {
    let result = match outcome {
        Outcome::Factor { flow_id } => SessionResult::Challenge { flow_id },
        Outcome::ConfirmEmail { flow_id } => SessionResult::Verify { flow_id },
        Outcome::Authenticated { actor, value } => {
            return authenticated(*actor, &value, origin, StatusCode::CREATED);
        }
    };
    (StatusCode::CREATED, Json(result)).into_response()
}

#[utoipa::path(
    post, path = "/api/v2/sessions/refresh", operation_id = "refreshSession", tag = "identity",
    responses(
        (status = 200, body = SessionResult),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn refresh_session<S: Sessions>(
    State((sessions, origin)): State<(S, String)>,
    User(actor): User,
    headers: HeaderMap,
) -> Result<Response> {
    let request = access::session::SessionRequest::refresh(&actor, session_digest(&headers)?);
    let (actor, value) = sessions.issue(request).await?;
    Ok(authenticated(actor, &value, &origin, StatusCode::OK))
}

#[utoipa::path(
    delete, path = "/api/v2/sessions/current", operation_id = "endSession", tag = "identity",
    responses(
        (status = 204),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn end_session<S: Sessions>(
    State((sessions, site_origin)): State<(S, String)>,
    User(_): User,
    headers: HeaderMap,
) -> Result<Response> {
    sessions.logout(session_digest(&headers)?).await?;
    Ok((
        StatusCode::NO_CONTENT,
        [("set-cookie", session_cookie("", 0, &site_origin))],
    )
        .into_response())
}

pub fn authenticated(actor: Actor, value: &str, origin: &str, status: StatusCode) -> Response {
    (
        status,
        [(
            "set-cookie",
            session_cookie(value, access::session::LIFETIME_SECONDS, origin),
        )],
        Json(SessionResult::Authenticated {
            user: Box::new(me(actor)),
        }),
    )
        .into_response()
}

pub fn routes<S: Sessions>(sessions: S, origin: String) -> Router {
    let state = (sessions, origin);
    Router::new()
        .route("/me", get(current_user))
        .route(
            "/sessions",
            post(create_session::<S>).with_state(state.clone()),
        )
        .route(
            "/sessions/refresh",
            post(refresh_session::<S>).with_state(state.clone()),
        )
        .route(
            "/sessions/current",
            delete(end_session::<S>).with_state(state),
        )
}
