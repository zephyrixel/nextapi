use crate::http::session::Sensitive;
use crate::http::{
    Operation,
    error::Error,
    session::{Admin, authenticator_code},
    write::{authenticated, id},
};
use application::{
    resources::{
        Authorization,
        transfer::{Preview, Transfer},
    },
    write::AuthenticatedWrite,
};
use axum::{
    Json, Router,
    extract::State,
    http::HeaderMap,
    routing::{get, post},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

type Export = Operation<(), Transfer>;
type Plan = Operation<(AuthenticatedWrite, Transfer), Preview>;
type Import = Operation<(AuthenticatedWrite, i64, Transfer), i64>;
type Replace<M> = Operation<(AuthenticatedWrite, Vec<Authorization<M>>), i64>;

pub fn routes<M: Serialize + DeserializeOwned + Send + 'static>(
    export_op: Export,
    plan: Plan,
    apply: Import,
    verification: Sensitive,
    replace: Replace<M>,
) -> Router {
    Router::new()
        .route(
            "/admin/resources",
            get(export)
                .with_state(export_op)
                .merge(post(import).with_state(apply)),
        )
        .route("/admin/resources/preview", post(preview).with_state(plan))
        .route(
            "/admin/resources/authorizations",
            post(authorizations::<M>).with_state((verification, replace)),
        )
}
async fn export(State(export): State<Export>, Admin(_): Admin) -> Result<Json<Transfer>, Error> {
    Ok(Json(export(()).await?))
}

async fn preview(
    State(plan): State<Plan>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(batch): Json<Transfer>,
) -> Result<Json<Preview>, Error> {
    let write = authenticated(&actor, &h, None, &batch)?;
    Ok(Json(plan((write, batch)).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Apply {
    preview_id: String,
    batch: Transfer,
}
async fn import(
    State(apply): State<Import>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(input): Json<Apply>,
) -> Result<Json<String>, Error> {
    let write = authenticated(&actor, &h, None, &input.batch)?;
    Ok(Json(
        apply((write, id(&input.preview_id)?, input.batch))
            .await?
            .to_string(),
    ))
}

// Keep the material opaque and fingerprint its provider-defined serialization.
async fn authorizations<M: Serialize + DeserializeOwned + Send>(
    State((verify, replace)): State<(Sensitive, Replace<M>)>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(batch): Json<Vec<Authorization<M>>>,
) -> Result<Json<String>, Error> {
    verify((actor.id, authenticator_code(&h).map(str::to_owned))).await?;
    let write = authenticated(&actor, &h, None, &batch)?;
    Ok(Json(replace((write, batch)).await?.to_string()))
}
