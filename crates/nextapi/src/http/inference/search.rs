use super::*;
use serde_json::{Value, json};
use wire::native::{action::Search, search::QueryBody};

pub async fn search(
    State((engine, gate)): State<(crate::invoke::Driver, InvocationAccess)>,
    headers: HeaderMap,
    material: Credential,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    Json(q): Json<QueryBody>,
) -> Result<Response> {
    let kind = if uri.path().ends_with("/x_search") {
        Search::X
    } else {
        Search::Web
    };
    let input = q.input(kind).ok_or(ErrorCode::InvalidInput)?;
    run(engine, gate, headers, material, input).await
}

pub async fn alpha(
    State((engine, gate)): State<(crate::invoke::Driver, InvocationAccess)>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Value>,
) -> Result<Response> {
    let input = wire::native::search::alpha(body).ok_or(ErrorCode::InvalidInput)?;
    run(engine, gate, headers, material, input).await
}

pub async fn connector(
    State((integrations, search, waiting)): State<(
        crate::integrations::Configured,
        storage::PgSearch,
        std::sync::Arc<storage::RedisWaitRoom>,
    )>,
    Admin(actor): Admin,
    Path((provider, group)): Path<(String, i64)>,
    method: axum::http::Method,
    headers: HeaderMap,
) -> Result<Json<Value>> {
    let config = integrations.as_ref().ok_or(ErrorCode::NotFound)?;
    let client = config
        .connections
        .oauth
        .get(&provider)
        .ok_or(ErrorCode::NotFound)?;
    let quota = client.search_quota(group).ok_or(ErrorCode::Forbidden)?;
    if method == axum::http::Method::POST {
        waiting.throttle_subject("discovery", actor.id, 10).await?;
        client
            .test_search()
            .await
            .map_err(|_| ErrorCode::Upstream)?;
    } else if method == axum::http::Method::DELETE {
        let cmd = authenticated_write(&actor, &headers, Some(group), &provider)?;
        search.reset_search(cmd, &provider, group).await?;
    }
    let used = search.search_used(&provider, group).await?;
    Ok(Json(
        json!({"provider":provider,"group_id":group.to_string(),"quota":quota,"used":used}),
    ))
}
