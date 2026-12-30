use super::*;
use axum::extract::OriginalUri;
use serde_json::{Value, json};

pub async fn list(
    State(app): State<Services>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Result<Response> {
    discovery(app, headers, uri.path(), None).await
}

pub async fn get(
    State(app): State<Services>,
    headers: HeaderMap,
    Path(name): Path<String>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response> {
    discovery(app, headers, uri.path(), Some(name)).await
}

async fn discovery(
    app: Services,
    headers: HeaderMap,
    path: &str,
    name: Option<String>,
) -> Result<Response> {
    let invocation = app.store.authenticate(&grant_digest(&headers)?).await?;
    let models = app
        .store
        .models(&[invocation.group.get()], ledger::Dimension::TotalTokens)
        .await?;
    let operations: &[&str] = if path.starts_with("/backend-api/codex/") {
        &["responses"]
    } else {
        &["chat", "responses", "messages"]
    };
    let mut data = Vec::new();
    for row in models {
        if !row.billable || name.as_ref().is_some_and(|name| *name != row.model) {
            continue;
        }
        if operations.iter().any(|operation| {
            app.deployment
                .route(&row.platform, &row.model, operation)
                .is_some_and(|route| route.available(&row.providers))
        }) {
            data.push(json!({"id":row.model,"object":"model","created":0,"owned_by":row.platform}));
        }
    }
    let result: Value = if name.is_some() {
        data.pop().ok_or(ErrorCode::NotFound)?
    } else {
        json!({"object":"list","data":data})
    };
    // Always authenticate and re-evaluate eligibility before a conditional hit.
    let revision = hex::encode(digest(
        serde_json::to_vec(&result).map_err(|_| ErrorCode::Unavailable)?,
    ));
    let mut reply = tagged(&revision, result);
    if let Some(tag) = reply.headers().get("etag")
        && headers.get("if-none-match") == Some(tag)
    {
        reply = (StatusCode::NOT_MODIFIED, [("etag", tag.clone())]).into_response();
    }
    Ok(reply)
}

/// Only the provider counts tokens. No generation permit, wallet hold or call
/// row is created for this read-only operation.
pub async fn count(
    State(app): State<Services>,
    headers: HeaderMap,
    Json(request): Json<wire::chat::CountRequest>,
) -> Result<Json<Value>> {
    let count = count_input(app, headers, request.into_chat(), "messages").await?;
    Ok(Json(json!({"input_tokens":count})))
}

pub async fn response_tokens(
    State(app): State<Services>,
    headers: HeaderMap,
    Json(request): Json<ResponsesRequest>,
) -> Result<Json<Value>> {
    let count = count_input(app, headers, request.into_chat(), "responses").await?;
    Ok(Json(
        json!({"object":"response.input_tokens","input_tokens":count}),
    ))
}

async fn count_input(
    app: Services,
    headers: HeaderMap,
    input: Option<Chat>,
    operation: &str,
) -> Result<u32> {
    let input = input
        .filter(Chat::valid)
        .filter(|c| !c.stream && c.max_tokens.is_none() && c.service_tier.is_none())
        .ok_or(ErrorCode::InvalidInput)?;
    let invocation = app.store.authenticate(&grant_digest(&headers)?).await?;
    let _permit = app
        .admission
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let config = app.integrations().ok_or(ErrorCode::Unsatisfied)?;
    let mut catalog = app
        .store
        .catalog(invocation.group.get(), &input.model, None)
        .await?;
    let route = app
        .deployment
        .route(catalog.route.platform.as_str(), &input.model, operation)
        .ok_or(ErrorCode::Unsatisfied)?;
    route.select(&mut catalog);
    let (provider, model) = match route {
        routing::Route::Remote {
            provider,
            model,
            protocol:
                providers::connector::Protocol::Messages | providers::connector::Protocol::Responses,
        } => (provider, model),
        routing::Route::Remote { .. } => return Err(ErrorCode::Unsatisfied),
        #[cfg(feature = "fixtures")]
        routing::Route::Fixture => return Err(ErrorCode::Unsatisfied),
    };
    let plan = catalog.into_plan(invocation, false, model.context_tokens, None)?;
    let account = plan.candidate(None).ok_or(ErrorCode::Unsatisfied)?;
    let (client, tokens) = config
        .credentials(&app.store, &plan, account, provider)
        .await?;
    client
        .count_tokens(&tokens, model, &input)
        .await
        .map_err(|error| match error {
            providers::oauth::Error::Limited => ErrorCode::RateLimited,
            _ => ErrorCode::Upstream,
        })
}
