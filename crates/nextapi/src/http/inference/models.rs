use super::*;
use axum::extract::OriginalUri;
use serde_json::{Value, json};

pub async fn list(
    State(app): State<Services>,
    material: Credential,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Result<Response> {
    discovery(app, material, headers, uri.path(), None).await
}

pub async fn get(
    State(app): State<Services>,
    material: Credential,
    headers: HeaderMap,
    Path(name): Path<String>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response> {
    discovery(app, material, headers, uri.path(), Some(name)).await
}

async fn discovery(
    app: Services,
    material: Credential,
    headers: HeaderMap,
    path: &str,
    name: Option<String>,
) -> Result<Response> {
    let invocation = material.authenticate(&app, "discovery", 300).await?;
    let models = app
        .store
        .models(
            invocation.user.get(),
            &[invocation.group.get()],
            ledger::Dimension::TotalTokens,
        )
        .await?;
    let gemini = path.starts_with("/v1beta/");
    let operations: &[&str] = if gemini {
        &["generateContent"]
    } else if path.starts_with("/backend-api/codex/") {
        &["responses"]
    } else {
        &["chat", "responses", "messages", "embeddings"]
    };
    let mut data = Vec::new();
    for row in models {
        if !row.billable || name.as_ref().is_some_and(|name| *name != row.model) {
            continue;
        }
        if operations.iter().any(|operation| {
            app.deployment
                .route(&row.platform, &row.model, operation)
                .is_some_and(|route| route.available(&row))
        }) {
            data.push(if gemini {
                json!({"name":format!("models/{}",row.model),"displayName":row.model,
                    "supportedGenerationMethods":["generateContent","countTokens"]})
            } else {
                json!({"id":row.model,"object":"model","created":0,"owned_by":row.platform})
            });
        }
    }
    let result: Value = if name.is_some() {
        data.pop().ok_or(ErrorCode::NotFound)?
    } else if gemini {
        json!({"models":data})
    } else {
        json!({"object":"list","data":data})
    };
    // Always authenticate and re-evaluate eligibility before a conditional hit.
    let revision = hex::encode(digest(
        serde_json::to_vec(&result).map_err(|_| ErrorCode::Unavailable)?,
    ));
    let mut reply = tagged(&revision, result);
    if let Some(tag) = reply.headers().get("etag")
        && headers
            .get_all("if-none-match")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(str::trim)
            .any(|v| v == "*" || v.strip_prefix("W/").unwrap_or(v).as_bytes() == tag.as_bytes())
    {
        reply = (StatusCode::NOT_MODIFIED, [("etag", tag.clone())]).into_response();
    }
    Ok(reply)
}

/// Only the provider counts tokens. No generation permit, wallet hold or call
/// row is created for this read-only operation.
pub async fn count(
    State(app): State<Services>,
    material: Credential,
    Json(request): Json<wire::chat::CountRequest>,
) -> Result<Json<Value>> {
    let chat = request.into_chat().ok_or(ErrorCode::InvalidInput)?;
    let count = count_input(app, material, Input::Conversation(chat, Format::Messages)).await?;
    Ok(Json(json!({"input_tokens":count})))
}

pub async fn response_tokens(
    State(app): State<Services>,
    material: Credential,
    Json(request): Json<ResponsesRequest>,
) -> Result<Json<Value>> {
    let chat = request.into_chat().ok_or(ErrorCode::InvalidInput)?;
    let count = count_input(app, material, Input::Conversation(chat, Format::Responses)).await?;
    Ok(Json(
        json!({"object":"response.input_tokens","input_tokens":count}),
    ))
}

pub async fn embed(
    State(app): State<Services>,
    material: Credential,
    headers: HeaderMap,
    Json(request): Json<wire::native::Embeddings>,
) -> Result<Response> {
    run(app, headers, material, Input::Embeddings(request)).await
}

pub async fn generate(
    State(app): State<Services>,
    material: Credential,
    headers: HeaderMap,
    Path(path): Path<String>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    Json(body): Json<wire::native::Generate>,
) -> Result<Response> {
    let (model, action) = path.rsplit_once(':').ok_or(ErrorCode::NotFound)?;
    let stream = match (action, query.as_deref()) {
        ("streamGenerateContent", Some("alt=sse")) => true,
        ("generateContent" | "countTokens", None) => false,
        ("streamGenerateContent" | "generateContent" | "countTokens", _) => {
            return Err(ErrorCode::InvalidInput);
        }
        _ => return Err(ErrorCode::NotFound),
    };
    let input = Input::Generate {
        model: model.to_owned(),
        body,
        stream,
    };
    if action == "countTokens" {
        let count = count_input(app, material, input).await?;
        return Ok(Json(json!({"totalTokens":count})).into_response());
    }
    run(app, headers, material, input).await
}

async fn count_input(app: Services, material: Credential, input: Input) -> Result<u32> {
    if !input.valid()
        || match &input {
            Input::Conversation(c, _) => {
                c.stream || c.max_tokens.is_some() || c.service_tier.is_some()
            }
            Input::Generate { body, .. } => body.max_output().is_some(),
            _ => true,
        }
    {
        return Err(ErrorCode::InvalidInput);
    }
    let invocation = material.authenticate(&app, "count", 60).await?;
    let _permit = app
        .admission
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let config = app.integrations().ok_or(ErrorCode::Unsatisfied)?;
    let mut catalog = app
        .store
        .catalog(invocation.group.get(), input.model(), None)
        .await?;
    let route = app
        .deployment
        .route(
            catalog.route.platform.as_str(),
            input.model(),
            input.operation(),
        )
        .ok_or(ErrorCode::Unsatisfied)?;
    route.select(&mut catalog);
    let (provider, model) = match route {
        routing::Route::Remote {
            provider,
            model,
            protocol:
                providers::connector::Protocol::Messages
                | providers::connector::Protocol::Responses
                | providers::connector::Protocol::Generate,
        } => (provider, model),
        routing::Route::Remote { .. } => return Err(ErrorCode::Unsatisfied),
        #[cfg(feature = "fixtures")]
        routing::Route::Fixture => return Err(ErrorCode::Unsatisfied),
    };
    app.store
        .personalize(
            &mut catalog,
            &invocation,
            material.previous,
            material.affinity.as_deref(),
        )
        .await?;
    let plan = catalog.into_plan(invocation, false, model.context_tokens, None)?;
    let account = plan.candidate(None).ok_or(ErrorCode::Unsatisfied)?;
    let (client, tokens) = config
        .credentials(&app.store, &plan, account, provider)
        .await?;
    match &input {
        Input::Conversation(chat, _) => client.count_tokens(&tokens, model, chat).await,
        Input::Generate { body, .. } => client.count_gemini(&tokens, model, body).await,
        _ => return Err(ErrorCode::Unsatisfied),
    }
    .map_err(|error| match error {
        providers::oauth::Error::Limited => ErrorCode::RateLimited,
        _ => ErrorCode::Upstream,
    })
}
