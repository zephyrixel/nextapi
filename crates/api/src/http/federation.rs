use super::{error::Error, session::cookie};
use application::registration::Purpose;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Deserialize, ToSchema)]
#[serde(tag = "purpose", rename_all = "snake_case", deny_unknown_fields)]
pub enum Start {
    Login { terms_revision: Option<String> },
    Register { terms_revision: Option<String> },
    Bind,
    Account { account_id: String },
}
#[derive(Serialize, ToSchema)]
pub struct AuthorizationLink {
    pub url: String,
}
#[derive(Deserialize)]
pub struct Callback {
    pub state: String,
    #[serde(alias = "authCode")]
    pub code: Option<String>,
    pub error: Option<String>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in=Query)]
pub struct Destination {
    pub return_to: Option<String>,
}

impl From<Start> for Purpose {
    fn from(start: Start) -> Self {
        match start {
            Start::Login { terms_revision } => Self::Login { terms_revision },
            Start::Register { terms_revision } => Self::Register { terms_revision },
            Start::Bind => Self::Bind,
            Start::Account { account_id } => Self::Account { account_id },
        }
    }
}

pub fn flow_browser(headers: &HeaderMap) -> Result<&str, Error> {
    cookie(headers, "flow")?.ok_or(Error::Unauthenticated)
}

pub fn flow_cookie(browser: &str, path: &str, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("flow={browser}; HttpOnly; SameSite=Lax; Path={path}; Max-Age=600{secure}")
}

pub fn browser_redirect(headers: &HeaderMap) -> bool {
    headers
        .get("accept")
        .and_then(|header| header.to_str().ok())
        .is_some_and(|accept| accept.contains("text/html"))
}

pub mod options;
pub mod resets;

use application::{
    login::Outcome,
    members::Identities,
    registration::{FlowEnd, FlowStart, ReturnedFlow},
    write::Failure,
};
use axum::{
    Json, Router,
    extract::{OriginalUri, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::future::Future;

#[utoipa::path(get,path="/api/v2/me/identities",tag="super::federation",operation_id="linkedIdentities",
    responses((status=200,body=[String]),(status="default",body=super::error::ErrorEnvelope)))]
pub async fn identities<I: Identities>(
    State((store, issuers)): State<(I, Option<std::sync::Arc<[(String, String)]>>)>,
    super::session::User(actor): super::session::User,
) -> Result<Json<Vec<String>>, Error> {
    let Some(issuers) = issuers else {
        return Ok(Json(Vec::new()));
    };
    let linked = store.identity_issuers(actor.id).await?;
    Ok(Json(
        issuers
            .iter()
            .filter(|(_, issuer)| linked.contains(issuer))
            .map(|(name, _)| name.clone())
            .collect(),
    ))
}

type SessionCookie = Result<Option<Vec<u8>>, Failure>;

#[utoipa::path(post,path="/api/v2/oauth/{provider}/start",tag="super::federation",operation_id="startAuthorization",
    params(("provider"=String,Path),Destination),request_body=Start,
    responses((status=200,body=AuthorizationLink),(status="default",body=super::error::ErrorEnvelope)))]
pub async fn start<S, F>(
    State((origin, start)): State<(String, S)>,
    Path(name): Path<String>,
    headers: HeaderMap,
    Query(destination): Query<Destination>,
    Json(input): Json<Start>,
) -> Result<Response, Error>
where
    S: Fn(String, Purpose, Result<Option<String>, Failure>, Result<Vec<u8>, Failure>) -> F,
    F: Future<Output = Result<FlowStart, Error>>,
{
    let return_path = match destination.return_to {
        Some(path)
            if !matches!(
                path.as_str(),
                "/auth/callback" | "/profile" | "/dashboard" | "/purchase"
            ) =>
        {
            Err(Failure::Invalid)
        }
        value => Ok(value),
    };
    let session = super::session::session_digest(&headers).map_err(|_| Failure::Authentication);
    let flow = start(name, input.into(), return_path, session).await?;
    let path = flow
        .callback
        .strip_prefix(&origin)
        .ok_or(Error::Unavailable)?;
    let cookie = flow_cookie(&flow.browser, path, origin.starts_with("https:"));
    Ok((
        [("set-cookie", cookie)],
        Json(AuthorizationLink { url: flow.url }),
    )
        .into_response())
}

async fn callback<C, F>(
    State((origin, finish)): State<(String, C)>,
    Path(name): Path<String>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    Query(query): Query<Callback>,
) -> Result<Response, Error>
where
    C: Fn(String, ReturnedFlow, SessionCookie) -> F,
    F: Future<Output = Result<FlowEnd, Error>>,
{
    let browser = flow_browser(&headers);
    let session = cookie(&headers, "session")
        .map(|cookie| cookie.map(super::session::digest))
        .map_err(|_| Failure::Authentication);
    let browser_return = browser_redirect(&headers);
    let flow = finish(
        uri.path().to_owned(),
        ReturnedFlow {
            name,
            state: query.state,
            browser: browser
                .map(str::to_owned)
                .map_err(|_| Failure::Authentication),
            denied: query.error.is_some(),
            code: query.code,
        },
        session,
    )
    .await?;
    if let Some(Outcome::Factor { flow_id }) = &flow.login
        && browser_return
    {
        return Ok(pending_factor(flow_id, &origin));
    }
    let mut response = flow.login.map_or_else(
        || StatusCode::NO_CONTENT.into_response(),
        |outcome| super::control::sessions::login_response(outcome, &origin),
    );
    if browser_return {
        *response.status_mut() = StatusCode::SEE_OTHER;
        response.headers_mut().insert(
            "location",
            flow.redirect.parse().map_err(|_| Error::Unavailable)?,
        );
        *response.body_mut() = axum::body::Body::empty();
    }
    Ok(response)
}

fn pending_factor(flow: &str, origin: &str) -> Response {
    let secure = if origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "pending={flow}; HttpOnly; SameSite=Strict; Path=/api/v2/sessions/verify; Max-Age=180{secure}"
    );
    (
        StatusCode::SEE_OTHER,
        [
            ("set-cookie", cookie),
            ("location", "/auth/callback?step=challenge".into()),
        ],
    )
        .into_response()
}

pub fn routes<I, S, SF, C, CF>(
    origin: String,
    store: I,
    issuers: Option<Vec<(String, String)>>,
    start_flow: S,
    finish: C,
) -> Router
where
    I: Identities,
    S: Fn(String, Purpose, Result<Option<String>, Failure>, Result<Vec<u8>, Failure>) -> SF
        + Clone
        + Send
        + Sync
        + 'static,
    SF: Future<Output = Result<FlowStart, Error>> + Send + 'static,
    C: Fn(String, ReturnedFlow, SessionCookie) -> CF + Clone + Send + Sync + 'static,
    CF: Future<Output = Result<FlowEnd, Error>> + Send + 'static,
{
    let callback = get(callback::<C, CF>).with_state((origin.clone(), finish));
    Router::new()
        .route(
            "/me/identities",
            get(identities::<I>).with_state((store, issuers.map(Into::into))),
        )
        .route(
            "/oauth/{provider}/start",
            post(start::<S, SF>).with_state((origin, start_flow)),
        )
        .route("/oauth/{provider}/callback", callback.clone())
        .route("/auth/callback/{provider}", callback)
}
