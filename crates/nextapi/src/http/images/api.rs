//! Credential-authenticated inference endpoints.
use super::{Generation, download, submit};
use crate::http::{common::*, dto::ErrorCode, inference::Credential};
use base64::{Engine, engine::general_purpose::STANDARD};
use gateway::media::ImageAction;
use serde_json::{Value, json};
use storage::pg::jobs::Image;
use tokio::time::{Duration, sleep};

pub(in crate::http) async fn create(
    State(app): State<Services>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Generation>,
) -> Result<(StatusCode, Json<Value>)> {
    let inv = material.authenticate(&app, "images", 120).await?;
    let batch = submit(&app, &headers, inv, body).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id":batch.to_string()}))))
}

pub(in crate::http) async fn sync(
    State(app): State<Services>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Generation>,
) -> Result<Response> {
    generate(app, headers, material, body, false).await
}

async fn generate(
    app: Services,
    headers: HeaderMap,
    material: Credential,
    body: Generation,
    tool: bool,
) -> Result<Response> {
    if body.n.unwrap_or(1) != 1 || app.integrations().is_none() {
        return Err(ErrorCode::Unsatisfied);
    }
    let inv = material.authenticate(&app, "images", 120).await?;
    let batch = submit(&app, &headers, inv.clone(), body).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(125);
    loop {
        sleep(Duration::from_millis(500)).await;
        if app.shutdown.is_cancelled() || tokio::time::Instant::now() >= deadline {
            return Ok(
                (StatusCode::ACCEPTED, Json(json!({"id":batch.to_string()}))).into_response(),
            );
        }
        let job = app.media_jobs.image(&inv, batch, ImageAction::Read).await?;
        match job.state.as_str() {
            "sending" | "queued" => continue,
            "completed" => {
                let _slot = app
                    .downloads
                    .try_acquire()
                    .map_err(|_| ErrorCode::Capacity)?;
                let image = app
                    .media_jobs
                    .image(&inv, batch, ImageAction::Content)
                    .await?;
                let data = STANDARD.encode(image.output.ok_or(ErrorCode::NotFound)?);
                if tool {
                    return Ok(Json(json!({"id":batch.to_string(),"object":"response","status":"completed","created_at":chrono::Utc::now().timestamp(),
                        "output":[{"type":"image_generation_call","id":format!("{batch}.0"),"status":"completed","result":data}]})).into_response());
                }
                return Ok(Json(json!({"id":batch.to_string(),"created":chrono::Utc::now().timestamp(),"data":[{"b64_json":data}]})).into_response());
            }
            _ => return Err(ErrorCode::Upstream),
        }
    }
}

fn action(method: axum::http::Method) -> ImageAction {
    match method {
        axum::http::Method::POST => ImageAction::Cancel,
        axum::http::Method::DELETE => ImageAction::Delete,
        _ => ImageAction::Read,
    }
}
fn metadata(item: Image) -> Value {
    json!({"id":item.call_id.to_string(),"batch_id":item.batch_id.to_string(),"status":item.state,"expires_at":item.retain_until.to_rfc3339()})
}
pub(in crate::http) async fn task(
    State(app): State<Services>,
    material: Credential,
    Path(id): Path<i64>,
    method: axum::http::Method,
) -> Result<Json<Value>> {
    let inv = material.authenticate(&app, "images", 120).await?;
    Ok(Json(metadata(
        app.media_jobs.image(&inv, id, action(method)).await?,
    )))
}
pub(in crate::http) async fn batch(
    State(app): State<Services>,
    material: Credential,
    Path(id): Path<i64>,
    method: axum::http::Method,
) -> Result<Json<Vec<Value>>> {
    let inv = material.authenticate(&app, "images", 120).await?;
    Ok(Json(
        app.media_jobs
            .batch(&inv, id, action(method))
            .await?
            .into_iter()
            .map(metadata)
            .collect(),
    ))
}

pub(in crate::http) async fn content(
    State(app): State<Services>,
    material: Credential,
    Path(id): Path<i64>,
) -> Result<Response> {
    let inv = material.authenticate(&app, "images", 120).await?;
    download(&app, &inv, id, false).await
}
pub(in crate::http) async fn archive(
    State(app): State<Services>,
    material: Credential,
    Path(id): Path<i64>,
) -> Result<Response> {
    let inv = material.authenticate(&app, "images", 120).await?;
    download(&app, &inv, id, true).await
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct ImageTool {
    model: String,
    input: String,
    tools: [Tool; 1],
}
#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Tool {
    ImageGeneration { size: Option<String> },
}

pub(in crate::http) async fn tool(
    app: Services,
    headers: HeaderMap,
    material: Credential,
    tool: ImageTool,
) -> Result<Response> {
    let [Tool::ImageGeneration { size }] = tool.tools;
    generate(
        app,
        headers,
        material,
        Generation {
            model: tool.model,
            prompt: tool.input,
            n: Some(1),
            size,
            source: None,
        },
        true,
    )
    .await
}

pub(in crate::http) async fn edit(
    State(app): State<Services>,
    headers: HeaderMap,
    material: Credential,
    mut multipart: axum::extract::Multipart,
) -> Result<Response> {
    let _permit = app
        .inflating
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let mut source = None;
    let mut fields = std::collections::BTreeMap::new();
    let read = async {
        while let Some(mut field) = multipart
            .next_field()
            .await
            .map_err(|_| ErrorCode::InvalidInput)?
        {
            let name = field.name().ok_or(ErrorCode::InvalidInput)?.to_string();
            let image = name == "image";
            if image && (source.is_some() || field.content_type() != Some("image/png"))
                || !image
                    && (!matches!(name.as_str(), "model" | "prompt" | "size" | "n")
                        || fields.contains_key(&name))
            {
                return Err(ErrorCode::InvalidInput);
            }
            let limit = if image { 8 * 1024 * 1024 } else { 4096 };
            let mut data = Vec::new();
            while let Some(chunk) = field.chunk().await.map_err(|_| ErrorCode::InvalidInput)? {
                if data.len() + chunk.len() > limit {
                    return Err(ErrorCode::InvalidInput);
                }
                data.extend_from_slice(&chunk);
            }
            if image {
                source = Some(data)
            } else {
                fields.insert(
                    name,
                    String::from_utf8(data).map_err(|_| ErrorCode::InvalidInput)?,
                );
            }
        }
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(30), read)
        .await
        .map_err(|_| ErrorCode::Timeout)??;
    let image = source.ok_or(ErrorCode::InvalidInput)?;
    let image = tokio::task::spawn_blocking(move || providers::images::clean_png(image))
        .await
        .map_err(|_| ErrorCode::Unavailable)?
        .ok_or(ErrorCode::InvalidInput)?;
    drop(_permit);
    let body = Generation {
        model: fields.remove("model").ok_or(ErrorCode::InvalidInput)?,
        prompt: fields.remove("prompt").ok_or(ErrorCode::InvalidInput)?,
        size: fields.remove("size"),
        n: fields
            .remove("n")
            .map(|n| n.parse())
            .transpose()
            .map_err(|_| ErrorCode::InvalidInput)?,
        source: Some(image),
    };
    generate(app, headers, material, body, false).await
}
