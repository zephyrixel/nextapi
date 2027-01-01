//! Credential-authenticated inference endpoints.
use super::{Generation, download, submit};
use crate::http::inference::InvocationCredential as _;
use crate::http::{common::*, dto::ErrorCode, inference::Credential};
use base64::{Engine, engine::general_purpose::STANDARD};
use gateway::media::ImageAction;
use serde_json::{Value, json};
use storage::pg::jobs::Image;
use tokio::time::{Duration, sleep};

#[derive(Clone)]
pub(crate) struct GenerationRequest {
    pub(crate) batch: super::BatchSubmission,
    pub(crate) access: super::super::inference::InvocationAccess,
    pub(crate) downloads: crate::composition::Downloads,
    pub(crate) shutdown: tokio_util::sync::CancellationToken,
}
pub(in crate::http) async fn create(
    State((gate, submission)): State<(
        super::super::inference::InvocationAccess,
        super::BatchSubmission,
    )>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Generation>,
) -> Result<(StatusCode, Json<Value>)> {
    let inv = material.authenticate(&gate, "images", 120).await?;
    let batch = submit(&submission, &headers, inv, body).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id":batch.to_string()}))))
}

pub(in crate::http) async fn sync(
    State(generation): State<GenerationRequest>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Generation>,
) -> Result<Response> {
    generate(generation, headers, material, body, false).await
}

async fn generate(
    generation: GenerationRequest,
    headers: HeaderMap,
    material: Credential,
    body: Generation,
    tool: bool,
) -> Result<Response> {
    if body.n.unwrap_or(1) != 1 || generation.batch.integrations.as_ref().is_none() {
        return Err(ErrorCode::Unsatisfied);
    }
    let inv = material
        .authenticate(&generation.access, "images", 120)
        .await?;
    let batch = submit(&generation.batch, &headers, inv.clone(), body).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(125);
    loop {
        sleep(Duration::from_millis(500)).await;
        if generation.shutdown.is_cancelled() || tokio::time::Instant::now() >= deadline {
            return Ok(
                (StatusCode::ACCEPTED, Json(json!({"id":batch.to_string()}))).into_response(),
            );
        }
        let job = generation
            .batch
            .media_jobs
            .image(&inv, batch, ImageAction::Read)
            .await?;
        match job.state.as_str() {
            "sending" | "queued" => continue,
            "completed" => {
                let _slot = generation
                    .downloads
                    .0
                    .try_acquire()
                    .map_err(|_| ErrorCode::Capacity)?;
                let image = generation
                    .batch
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
    State((gate, jobs)): State<(
        super::super::inference::InvocationAccess,
        storage::PgMediaJobs,
    )>,
    material: Credential,
    Path(id): Path<i64>,
    method: axum::http::Method,
) -> Result<Json<Value>> {
    let inv = material.authenticate(&gate, "images", 120).await?;
    Ok(Json(metadata(jobs.image(&inv, id, action(method)).await?)))
}
pub(in crate::http) async fn batch(
    State((gate, jobs)): State<(
        super::super::inference::InvocationAccess,
        storage::PgMediaJobs,
    )>,
    material: Credential,
    Path(id): Path<i64>,
    method: axum::http::Method,
) -> Result<Json<Vec<Value>>> {
    let inv = material.authenticate(&gate, "images", 120).await?;
    Ok(Json(
        jobs.batch(&inv, id, action(method))
            .await?
            .into_iter()
            .map(metadata)
            .collect(),
    ))
}

pub(in crate::http) async fn content(
    State((gate, downloads, jobs)): State<(
        super::super::inference::InvocationAccess,
        crate::composition::Downloads,
        storage::PgMediaJobs,
    )>,
    material: Credential,
    Path(id): Path<i64>,
) -> Result<Response> {
    let inv = material.authenticate(&gate, "images", 120).await?;
    download(&downloads, &jobs, &inv, id, false).await
}
pub(in crate::http) async fn archive(
    State((gate, downloads, jobs)): State<(
        super::super::inference::InvocationAccess,
        crate::composition::Downloads,
        storage::PgMediaJobs,
    )>,
    material: Credential,
    Path(id): Path<i64>,
) -> Result<Response> {
    let inv = material.authenticate(&gate, "images", 120).await?;
    download(&downloads, &jobs, &inv, id, true).await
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
    generation: GenerationRequest,
    headers: HeaderMap,
    material: Credential,
    tool: ImageTool,
) -> Result<Response> {
    let [Tool::ImageGeneration { size }] = tool.tools;
    generate(
        generation,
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
    State((generation, inflating)): State<(GenerationRequest, api::http::boundary::InflationLimit)>,
    headers: HeaderMap,
    material: Credential,
    mut multipart: axum::extract::Multipart,
) -> Result<Response> {
    let _permit = inflating.0.try_acquire().map_err(|_| ErrorCode::Capacity)?;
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
    generate(generation, headers, material, body, false).await
}
