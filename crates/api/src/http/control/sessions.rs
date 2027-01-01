use crate::http::{
    error::{Error, ErrorEnvelope},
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

// Keep HTTP names in the adapter. The exhaustive conversion makes new policy
// actions a compile-time decision for the control API.
macro_rules! actions {
    ($($action:ident),+ $(,)?) => {
        #[derive(Serialize, Deserialize, ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum Action { $($action),+ }

        impl From<access::Action> for Action {
            fn from(action: access::Action) -> Self {
                match action {
                    $(access::Action::$action => Self::$action),+
                }
            }
        }
    };
}

actions! {
    Read,
    List,
    Create,
    Update,
    Revoke,
    Delete,
    Export,
    SelfCheck,
    Consume,
    Retrieve,
    Cancel,
    PreviewRoute,
    SetPrice,
    Publish,
    Diagnose,
    ViewCost,
    Adjust,
    RequestRefund,
    ApproveRefund,
    Fulfill,
    ResolveReview,
    Delegate,
    Audit,
    Install,
    Backup,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Me {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    pub id: String,
    pub display_name: String,
    pub groups: Vec<String>,
    pub actions: Vec<Action>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delegated_actions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub batch_group_ids: Vec<String>,
    /// Required for delegated review access, independently of scheduling groups.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_group_ids: Vec<String>,
    /// Merchant instances for delegated order reads and refund approvals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order_instance_ids: Vec<String>,
    /// Wallet owners for reconciliation, including personal quota windows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reconciliation_owner_ids: Vec<String>,
    /// Delegated settings access requires explicit site, billing or gateway sections.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setting_sections: Vec<String>,
    pub authority_revision: String,
}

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
    let result = match outcome {
        Outcome::Factor { flow_id } => SessionResult::Challenge { flow_id },
        Outcome::ConfirmEmail { flow_id } => SessionResult::Verify { flow_id },
        Outcome::Authenticated { actor, value } => {
            return Ok(authenticated(*actor, &value, &origin, StatusCode::CREATED));
        }
    };
    Ok((StatusCode::CREATED, Json(result)).into_response())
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
    let request = access::session::SessionRequest {
        user: actor.id,
        revision: actor.revision,
        generation: Some(actor.password_generation),
        replace: Some(session_digest(&headers)?),
    };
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

pub fn me(actor: Actor) -> Me {
    Me {
        avatar: actor.avatar,
        id: actor.id.to_string(),
        display_name: actor.display_name.unwrap_or(actor.name),
        groups: actor.groups.iter().map(i64::to_string).collect(),
        delegated_actions: actor.scopes,
        setting_sections: actor.setting_sections,
        reconciliation_owner_ids: actor
            .reconciliation_owners
            .iter()
            .map(i64::to_string)
            .collect(),
        order_instance_ids: actor.order_instances.iter().map(i64::to_string).collect(),
        review_group_ids: actor.review_groups.iter().map(i64::to_string).collect(),
        batch_group_ids: actor.batch_groups.iter().map(i64::to_string).collect(),
        actions: access::console::actions(actor.admin)
            .into_iter()
            .map(Action::from)
            .collect(),
        authority_revision: actor.revision.to_string(),
    }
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

fn tagged(revision: &str, value: impl Serialize) -> Response {
    ([("etag", format!("\"{revision}\""))], Json(value)).into_response()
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
