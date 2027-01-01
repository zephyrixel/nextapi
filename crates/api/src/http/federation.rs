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
