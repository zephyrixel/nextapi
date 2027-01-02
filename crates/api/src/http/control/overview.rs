use crate::http::shared::overview::*;
use application::overview::Reports;
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::Utc;
use serde::Deserialize;

use crate::http::{
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{Admin, User},
    write::account_query,
};

type Result<T> = std::result::Result<T, Error>;

pub fn routes<R: Reports>(reports: R) -> Router {
    Router::new()
        .route(
            "/me/overview",
            get(workspace::<R>).with_state(reports.clone()),
        )
        .route(
            "/admin/overview",
            get(operations::<R>).with_state(reports.clone()),
        )
        .route(
            "/admin/accounts/activity",
            get(activity::<R>).with_state(reports.clone()),
        )
        .route("/admin/users", get(users::<R>).with_state(reports))
}

#[utoipa::path(get,path="/api/v2/me/overview",operation_id="getWorkspace",
    responses((status=200,body=Workspace),(status="default",body=ErrorEnvelope)))]
pub async fn workspace<R: Reports>(
    State(overview): State<R>,
    User(actor): User,
) -> Result<Json<Workspace>> {
    Ok(Json(
        workspace_view(
            &overview,
            actor.id.try_into().map_err(|_| Error::InvalidInput)?,
        )
        .await?,
    ))
}

#[utoipa::path(get,path="/api/v2/admin/overview",operation_id="getOperations",
    responses((status=200,body=Operations),(status="default",body=ErrorEnvelope)))]
pub async fn operations<R: Reports>(
    State(overview): State<R>,
    Admin(_): Admin,
) -> Result<Json<Operations>> {
    Ok(Json(operations_view(&overview).await?))
}

#[utoipa::path(get,path="/api/v2/admin/users",operation_id="searchUsers",params(SearchUsers),
    responses((status=200,body=Page<UserRow>),(status="default",body=ErrorEnvelope)))]
pub async fn users<R: Reports>(
    State(overview): State<R>,
    Admin(_): Admin,
    Query(query): Query<SearchUsers>,
) -> Result<Json<Page<UserRow>>> {
    Ok(Json(user_page(&overview, query).await?))
}

#[derive(Deserialize)]
pub struct Accounts {
    ids: String,
}

#[utoipa::path(get,path="/api/v2/admin/accounts/activity",operation_id="accountActivity",
    params(("ids"=String,Query)),responses((status=200,body=Vec<AccountActivity>),(status="default",body=ErrorEnvelope)))]
pub async fn activity<R: Reports>(
    State(overview): State<R>,
    Admin(_): Admin,
    Query(q): Query<Accounts>,
) -> Result<Json<Vec<AccountActivity>>> {
    let accounts = account_query(&q.ids)?;
    let rows = overview.activity(Utc::now(), &accounts).await?;
    Ok(Json(rows.into_iter().map(Into::into).collect()))
}
