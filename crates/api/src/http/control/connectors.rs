use crate::http::{
    Operation,
    error::Error,
    session::{Admin, digest},
    write::authenticated,
};
use application::resources::connectors::{Access, Change, Policy, Search, SearchAction, Usage};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, Method, StatusCode},
    routing::{get, put},
};
use serde_json::{Value, json};

pub fn routes(
    read: Operation<i64, Access>,
    save: Operation<Change, ()>,
    search: Operation<Search, Usage>,
) -> Router {
    Router::new()
        .route(
            "/admin/accounts/{id}/grok",
            get(policy)
                .with_state(read)
                .merge(put(set_policy).with_state(save)),
        )
        .route(
            "/admin/search/{provider}/{group}",
            get(connector)
                .post(connector)
                .delete(connector)
                .with_state(search),
        )
}

async fn policy(
    State(read): State<Operation<i64, Access>>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Access>, Error> {
    Ok(Json(read(id).await?))
}
async fn set_policy(
    State(save): State<Operation<Change, ()>>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
    h: HeaderMap,
    Json(input): Json<Policy>,
) -> Result<StatusCode, Error> {
    let cmd = authenticated(&actor, &h, Some(id), &input)?;
    save(input.change(cmd, id, digest)?).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn connector(
    State(search): State<Operation<Search, Usage>>,
    Admin(actor): Admin,
    Path((provider, group)): Path<(String, i64)>,
    method: Method,
    h: HeaderMap,
) -> Result<Json<Value>, Error> {
    let action = match method {
        Method::POST => SearchAction::Probe(actor.id),
        Method::DELETE => SearchAction::Reset(authenticated(&actor, &h, Some(group), &provider)?),
        _ => SearchAction::Inspect,
    };
    let Usage { quota, used } = search(Search {
        provider: provider.clone(),
        group,
        action,
    })
    .await?;
    Ok(Json(
        json!({"provider":provider,"group_id":group.to_string(),"quota":quota,"used":used}),
    ))
}
