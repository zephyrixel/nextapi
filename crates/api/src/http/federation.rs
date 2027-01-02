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

use super::Operation;
use application::{
    login::Outcome,
    registration::{ExternalBegin, ExternalReturn, FlowEnd, FlowStart, Issuers, ReturnedFlow},
    write::Failure,
};
use axum::{
    Json, Router,
    extract::{OriginalUri, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};

#[utoipa::path(get,path="/api/v2/me/identities",tag="super::federation",operation_id="linkedIdentities",
    responses((status=200,body=[String]),(status="default",body=super::error::ErrorEnvelope)))]
pub async fn identities(
    State((store, issuers)): State<(IdentityIssuers, Option<Issuers>)>,
    super::session::User(actor): super::session::User,
) -> Result<Json<Vec<String>>, Error> {
    let Some(issuers) = issuers else {
        return Ok(Json(Vec::new()));
    };
    let linked = store(actor.id).await?;
    Ok(Json(application::registration::linked_providers(
        &issuers, &linked,
    )))
}

type IdentityIssuers = Operation<i64, Vec<String>>;
type Begin = Operation<ExternalBegin, FlowStart>;
type Finish = Operation<ExternalReturn, FlowEnd>;

#[utoipa::path(post,path="/api/v2/oauth/{provider}/start",tag="super::federation",operation_id="startAuthorization",
    params(("provider"=String,Path),Destination),request_body=Start,
    responses((status=200,body=AuthorizationLink),(status="default",body=super::error::ErrorEnvelope)))]
pub async fn start(
    State((origin, start)): State<(String, Begin)>,
    Path(name): Path<String>,
    headers: HeaderMap,
    Query(destination): Query<Destination>,
    Json(input): Json<Start>,
) -> Result<Response, Error> {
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
    let flow = start(ExternalBegin {
        name,
        purpose: input.into(),
        return_path,
        session,
    })
    .await?;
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

pub fn callback_url(origin: &str, name: &str, alias: bool) -> String {
    if alias {
        format!("{origin}/api/v2/auth/callback/{name}")
    } else {
        format!("{origin}/api/v2/oauth/{name}/callback")
    }
}

async fn callback(
    State((origin, finish)): State<(String, Finish)>,
    Path(name): Path<String>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    Query(query): Query<Callback>,
) -> Result<Response, Error> {
    let browser = flow_browser(&headers);
    let session = cookie(&headers, "session")
        .map(|cookie| cookie.map(super::session::digest))
        .map_err(|_| Failure::Authentication);
    let browser_return = browser_redirect(&headers);
    let flow = finish(ExternalReturn {
        path: uri.path().to_owned(),
        flow: ReturnedFlow {
            name,
            state: query.state,
            browser: browser
                .map(str::to_owned)
                .map_err(|_| Failure::Authentication),
            denied: query.error.is_some(),
            code: query.code,
        },
        session,
    })
    .await?;
    callback_response(flow, browser_return, &origin)
}

fn callback_response(flow: FlowEnd, browser_return: bool, origin: &str) -> Result<Response, Error> {
    let (login, destination) = match flow {
        FlowEnd::AccountAuthorized => (None, Some("/admin/accounts".to_owned())),
        FlowEnd::Bound { return_path } => (None, return_path),
        FlowEnd::Login {
            outcome,
            return_path,
        } => (Some(outcome), return_path),
    };
    if let Some(Outcome::Factor { flow_id }) = &login
        && browser_return
    {
        return Ok(pending_factor(flow_id, origin));
    }
    let mut response = login.map_or_else(
        || StatusCode::NO_CONTENT.into_response(),
        |outcome| super::control::sessions::login_response(outcome, origin),
    );
    if browser_return {
        *response.status_mut() = StatusCode::SEE_OTHER;
        response.headers_mut().insert(
            "location",
            destination
                .as_deref()
                .unwrap_or("/auth/callback")
                .parse()
                .map_err(|_| Error::Unavailable)?,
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

pub fn routes(
    origin: String,
    store: IdentityIssuers,
    issuers: Option<Issuers>,
    start_flow: Begin,
    finish: Finish,
) -> Router {
    let callback = get(callback).with_state((origin.clone(), finish));
    Router::new()
        .route(
            "/me/identities",
            get(identities).with_state((store, issuers)),
        )
        .route(
            "/oauth/{provider}/start",
            post(start).with_state((origin, start_flow)),
        )
        .route("/oauth/{provider}/callback", callback.clone())
        .route("/auth/callback/{provider}", callback)
}

pub mod checks;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_destinations_follow_the_completed_flow() {
        for (flow, expected) in [
            (FlowEnd::AccountAuthorized, "/admin/accounts"),
            (FlowEnd::Bound { return_path: None }, "/auth/callback"),
            (
                FlowEnd::Bound {
                    return_path: Some("/profile".into()),
                },
                "/profile",
            ),
            (
                FlowEnd::Login {
                    outcome: Outcome::Factor {
                        flow_id: "synthetic-flow".into(),
                    },
                    return_path: Some("/purchase".into()),
                },
                "/auth/callback?step=challenge",
            ),
        ] {
            let response = callback_response(flow, true, "synthetic-origin").unwrap();
            assert_eq!(response.status(), StatusCode::SEE_OTHER);
            assert_eq!(response.headers()["location"], expected);
        }
    }

    #[test]
    fn api_callbacks_do_not_redirect() {
        let response =
            callback_response(FlowEnd::AccountAuthorized, false, "synthetic-origin").unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert!(!response.headers().contains_key("location"));
    }
}
