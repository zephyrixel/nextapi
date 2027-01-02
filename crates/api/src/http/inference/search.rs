use super::*;
use serde_json::Value;
use wire::native::{action::Search, search::QueryBody};

pub(super) async fn search(
    State(calls): State<Calls>,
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
    let input = q.input(kind).ok_or(Error::InvalidInput)?;
    run(calls, headers, material, input).await
}

pub(super) async fn alpha(
    State(calls): State<Calls>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Value>,
) -> Result<Response> {
    let input = wire::native::search::alpha(body).ok_or(Error::InvalidInput)?;
    run(calls, headers, material, input).await
}
