use crate::http::{
    error::{Error, ErrorEnvelope},
    session::User,
};
use application::factors::Authenticator;
use axum::{
    Json, Router,
    extract::State,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::future::Future;
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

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

#[utoipa::path(get,path="/api/v2/me/authenticator",tag="factors",operation_id="authenticator",
 responses((status=200,body=Enrollment),(status="default",body=ErrorEnvelope)))]
pub async fn status<A: Authenticator>(
    State(factors): State<A>,
    User(actor): User,
) -> Result<Json<Enrollment>> {
    Ok(Json(Enrollment {
        enabled: factors.enabled(actor.id).await?,
        setup: None,
    }))
}

#[utoipa::path(post,path="/api/v2/me/authenticator",tag="factors",operation_id="configureAuthenticator",request_body=FactorAction,
 responses((status=200,body=Enrollment),(status="default",body=ErrorEnvelope)))]
pub async fn configure<A, P, F>(
    State((authenticator, confirm)): State<(A, P)>,
    User(actor): User,
    Json(action): Json<FactorAction>,
) -> Result<Response>
where
    A: Authenticator,
    P: Fn(i64, String, String) -> F,
    F: Future<Output = Result<()>>,
{
    let enabled = matches!(action, FactorAction::Enable { .. });
    let setup = match action {
        FactorAction::Enroll { password } => {
            confirm(actor.id, actor.name.clone(), password).await?;
            Some(authenticator.enroll(&actor).await?)
        }
        FactorAction::Enable { code } | FactorAction::Disable { code } => {
            authenticator.configure(actor.id, &code, enabled).await?;
            None
        }
    };
    Ok((
        [("cache-control", "no-store")],
        Json(Enrollment { enabled, setup }),
    )
        .into_response())
}

pub fn routes<A, P, F>(authenticator: A, confirm: P) -> Router
where
    A: Authenticator,
    P: Fn(i64, String, String) -> F + Clone + Send + Sync + 'static,
    F: Future<Output = Result<()>> + Send + 'static,
{
    Router::new().route(
        "/me/authenticator",
        get(status::<A>)
            .with_state(authenticator.clone())
            .merge(post(configure::<A, P, F>).with_state((authenticator, confirm))),
    )
}
