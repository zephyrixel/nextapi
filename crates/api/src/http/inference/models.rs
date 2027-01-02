use super::*;
use crate::http::session::digest;
use axum::extract::OriginalUri;
use serde_json::{Value, json};

pub(super) async fn list(
    State(models): State<(Access, Directory)>,
    material: Credential,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Result<Response> {
    discovery(models, material, headers, uri.path(), None).await
}

pub(super) async fn get(
    State(models): State<(Access, Directory)>,
    material: Credential,
    headers: HeaderMap,
    Path(name): Path<String>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response> {
    discovery(models, material, headers, uri.path(), Some(name)).await
}

async fn discovery(
    (gate, models): (Access, Directory),
    material: Credential,
    headers: HeaderMap,
    path: &str,
    name: Option<String>,
) -> Result<Response> {
    let invocation = material.authenticate(&gate, Scope::Discovery).await?;
    let gemini = path.starts_with("/v1beta/") || path.starts_with("/antigravity/v1beta/");
    let codex = path.starts_with("/backend-api/codex/");
    if codex
        && headers
            .get("x-codex-catalog-version")
            .is_some_and(|v| v != "1")
    {
        return Err(Error::InvalidInput);
    }
    use gateway::discovery::{Format as CatalogFormat, Query as CatalogQuery};
    let format = if gemini {
        CatalogFormat::Gemini
    } else if codex {
        CatalogFormat::Codex
    } else {
        CatalogFormat::Standard
    };
    let entries = models((
        invocation,
        CatalogQuery {
            format,
            name: name.clone(),
            dedicated: material.dedicated,
        },
    ))
    .await?;
    let mut pinned = Vec::new();
    let mut data = Vec::new();
    for row in entries {
        let mut supported = row.methods;
        if gemini && supported.contains(&"generateContent") {
            supported.push("countTokens");
        }
        if codex && row.pinned {
            pinned.push(row.model.clone());
        }
        if row.default_alias {
            data.push(if gemini {
                json!({"name":"models/default","displayName":row.model,"pricingModel":row.model,
                        "supportedGenerationMethods":supported})
            } else {
                json!({"id":"default","object":"model","created":0,"owned_by":row.platform,
                        "resolved_model":row.model,"pricing_model":row.model})
            });
        } else {
            data.push(if gemini {
                json!({"name":format!("models/{}",row.model),"displayName":row.model,
                    "supportedGenerationMethods":supported})
            } else {
                json!({"id":row.model,"object":"model","created":0,"owned_by":row.platform})
            });
        }
    }
    let result: Value = if name.is_some() {
        data.pop().ok_or(Error::NotFound)?
    } else if codex {
        json!({"object":"list","data":data,"version":1,"pinned":pinned})
    } else if gemini {
        json!({"models":data})
    } else {
        json!({"object":"list","data":data})
    };
    // Always authenticate and re-evaluate eligibility before a conditional hit.
    let revision = hex::encode(digest(
        serde_json::to_vec(&result).map_err(|_| Error::Unavailable)?,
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

/// An explicit local estimate never falls back silently from an upstream failure.
pub(super) async fn count(
    State(calls): State<Calls>,
    material: Credential,
    headers: HeaderMap,
    Json(request): Json<wire::chat::CountRequest>,
) -> Result<Json<Value>> {
    let chat = request.into_chat().ok_or(Error::InvalidInput)?;
    let local = match headers.get("x-nextapi-count") {
        None => false,
        Some(v) if v == "local" => true,
        Some(_) => return Err(Error::InvalidInput),
    };
    let count = count_input(
        calls,
        material,
        Input::Conversation(chat, Format::Messages),
        local,
    )
    .await?;
    if local {
        return Ok(Json(json!({"input_tokens":count,"estimated":true})));
    }
    Ok(Json(json!({"input_tokens":count})))
}

pub(super) async fn response_tokens(
    State(calls): State<Calls>,
    material: Credential,
    Json(request): Json<ResponsesRequest>,
) -> Result<Json<Value>> {
    let chat = request.into_chat().ok_or(Error::InvalidInput)?;
    let count = count_input(
        calls,
        material,
        Input::Conversation(chat, Format::Responses),
        false,
    )
    .await?;
    Ok(Json(
        json!({"object":"response.input_tokens","input_tokens":count}),
    ))
}

pub(super) async fn embed(
    State(calls): State<Calls>,
    material: Credential,
    headers: HeaderMap,
    Json(request): Json<wire::native::Embeddings>,
) -> Result<Response> {
    run(calls, headers, material, Input::Embeddings(request)).await
}

pub(super) async fn generate(
    State(calls): State<Calls>,
    material: Credential,
    headers: HeaderMap,
    Path(path): Path<String>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    Json(body): Json<wire::native::Generate>,
) -> Result<Response> {
    let (model, action) = path.rsplit_once(':').ok_or(Error::NotFound)?;
    let stream = match (action, query.as_deref()) {
        ("streamGenerateContent", Some("alt=sse")) => true,
        ("generateContent" | "countTokens", None) => false,
        ("streamGenerateContent" | "generateContent" | "countTokens", _) => {
            return Err(Error::InvalidInput);
        }
        _ => return Err(Error::NotFound),
    };
    let input = Input::Generate {
        model: model.to_owned(),
        body,
        stream,
    };
    if action == "countTokens" {
        let count = count_input(calls, material, input, false).await?;
        return Ok(Json(json!({"totalTokens":count})).into_response());
    }
    run(calls, headers, material, input).await
}

async fn count_input(calls: Calls, material: Credential, input: Input, local: bool) -> Result<u32> {
    if !input.countable() {
        return Err(Error::InvalidInput);
    }
    let invocation = material.authenticate(&calls.gate, Scope::Count).await?;
    Ok((calls.count)(material.command(invocation), input, material.intent, local).await?)
}
