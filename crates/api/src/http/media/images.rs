use crate::http::{boundary::InflationLimit, error::Error};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use utoipa::ToSchema;

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Generation {
    pub model: String,
    pub prompt: String,
    pub n: Option<u8>,
    pub size: Option<String>,
    #[serde(skip)]
    pub source: Option<Vec<u8>>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageTool {
    model: String,
    input: String,
    tools: [Tool; 1],
}
#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Tool {
    ImageGeneration { size: Option<String> },
}

impl ImageTool {
    pub fn generation(self) -> Generation {
        let [Tool::ImageGeneration { size }] = self.tools;
        Generation {
            model: self.model,
            prompt: self.input,
            n: Some(1),
            size,
            source: None,
        }
    }
}

pub async fn edit(
    inflating: &InflationLimit,
    mut multipart: axum::extract::Multipart,
    clean: impl AsyncFnOnce(Vec<u8>) -> Result<Vec<u8>, Error>,
) -> Result<Generation, Error> {
    let _permit = inflating.0.try_acquire().map_err(|_| Error::Capacity)?;
    let mut source = None;
    let mut fields = std::collections::BTreeMap::new();
    let read = async {
        while let Some(mut field) = multipart
            .next_field()
            .await
            .map_err(|_| Error::InvalidInput)?
        {
            let name = field.name().ok_or(Error::InvalidInput)?.to_string();
            let image = name == "image";
            if image && (source.is_some() || field.content_type() != Some("image/png"))
                || !image
                    && (!matches!(name.as_str(), "model" | "prompt" | "size" | "n")
                        || fields.contains_key(&name))
            {
                return Err(Error::InvalidInput);
            }
            let limit = if image { 8 * 1024 * 1024 } else { 4096 };
            let mut data = Vec::new();
            while let Some(chunk) = field.chunk().await.map_err(|_| Error::InvalidInput)? {
                if data.len() + chunk.len() > limit {
                    return Err(Error::InvalidInput);
                }
                data.extend_from_slice(&chunk);
            }
            if image {
                source = Some(data)
            } else {
                fields.insert(
                    name,
                    String::from_utf8(data).map_err(|_| Error::InvalidInput)?,
                );
            }
        }
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(30), read)
        .await
        .map_err(|_| Error::Timeout)??;
    let image = clean(source.ok_or(Error::InvalidInput)?).await?;
    Ok(Generation {
        model: fields.remove("model").ok_or(Error::InvalidInput)?,
        prompt: fields.remove("prompt").ok_or(Error::InvalidInput)?,
        size: fields.remove("size"),
        n: fields
            .remove("n")
            .map(|n| n.parse())
            .transpose()
            .map_err(|_| Error::InvalidInput)?,
        source: Some(image),
    })
}

pub fn accepted(id: i64) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    (
        axum::http::StatusCode::ACCEPTED,
        axum::Json(serde_json::json!({"id":id.to_string()})),
    )
        .into_response()
}

pub fn generated(id: i64, data: Option<Vec<u8>>, tool: bool) -> axum::response::Response {
    use axum::{Json, response::IntoResponse as _};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde_json::json;
    let Some(data) = data else {
        return accepted(id);
    };
    let data = STANDARD.encode(data);
    let at = chrono::Utc::now().timestamp();
    if tool {
        Json(json!({"id":id.to_string(),"object":"response","status":"completed","created_at":at,
            "output":[{"type":"image_generation_call","id":format!("{id}.0"),"status":"completed","result":data}]})).into_response()
    } else {
        Json(json!({"id":id.to_string(),"created":at,"data":[{"b64_json":data}]})).into_response()
    }
}

pub async fn zip(files: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, Error> {
    tokio::task::spawn_blocking(move || -> zip::result::ZipResult<Vec<u8>> {
        use std::io::{Cursor, Write};
        let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in files {
            output.start_file(name, options)?;
            output.write_all(&data)?;
        }
        Ok(output.finish()?.into_inner())
    })
    .await
    .map_err(|_| Error::Unavailable)?
    .map_err(|_| Error::Unavailable)
}

pub fn download(mime: &str, bytes: Vec<u8>) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    (
        [
            ("content-type", mime),
            ("content-disposition", "attachment"),
            ("content-security-policy", "default-src 'none'; sandbox"),
        ],
        bytes,
    )
        .into_response()
}

use crate::http::{
    inference::{Access, Credential},
    session::digest,
    write::text,
};
use application::images::{Download, Generate, Jobs};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Response,
};
use gateway::{chat::Invocation, media::images};
use gateway::{
    invoke::entry::Scope,
    media::{ImageAction, images::Task},
};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Semaphore;
type Result<T, E = Error> = std::result::Result<T, E>;

pub mod console;
async fn submit(
    submission: &impl Generate,
    headers: &HeaderMap,
    inv: Invocation,
    body: Generation,
) -> Result<i64> {
    let count = body.n.unwrap_or(1);
    if !images::valid_request(&body.prompt, count, body.size.as_deref()) {
        return Err(Error::InvalidInput);
    }
    submission
        .screen(&inv, &body.prompt, body.source.as_deref())
        .await?;
    let meta = crate::http::write::metadata(
        headers,
        None,
        &(inv.grant.get(), &body, body.source.as_ref().map(digest)),
    )?;
    let alias = text(body.model)?;
    Ok(submission
        .submit(
            meta,
            inv,
            alias,
            count,
            images::Input {
                prompt: body.prompt,
                source: body.source,
            },
        )
        .await?)
}

async fn send(
    downloads: &impl Download,
    slots: &std::sync::Arc<tokio::sync::Semaphore>,
    inv: &Invocation,
    id: i64,
    batch: bool,
) -> Result<Response> {
    let _slot = slots.try_acquire().map_err(|_| Error::Capacity)?;
    let (mime, bytes) = if batch {
        let files = downloads.archive(inv, id).await?;
        (
            "application/zip",
            crate::http::media::images::zip(files).await?,
        )
    } else {
        downloads.content(inv, id).await?
    };
    Ok(crate::http::media::images::download(mime, bytes))
}
async fn create<G: Generate>(
    State((gate, submission)): State<(Access, G)>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Generation>,
) -> Result<(StatusCode, Json<Value>)> {
    let inv = material.authenticate(&gate, Scope::Images).await?;
    let batch = submit(&submission, &headers, inv, body).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id":batch.to_string()}))))
}

async fn sync<G: Generate>(
    State((generation, access)): State<(G, Access)>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Generation>,
) -> Result<Response> {
    generate(&generation, &access, headers, material, body, false).await
}

pub(in crate::http) async fn generate(
    generation: &impl Generate,
    access: &Access,
    headers: HeaderMap,
    material: Credential,
    body: Generation,
    tool: bool,
) -> Result<Response> {
    if !images::synchronous(body.n.unwrap_or(1), generation.configured()) {
        return Err(Error::Unsatisfied);
    }
    let inv = material.authenticate(access, Scope::Images).await?;
    let batch = submit(generation, &headers, inv.clone(), body).await?;
    let data = generation.wait(&inv, batch).await?;
    Ok(crate::http::media::images::generated(batch, data, tool))
}

fn action(method: axum::http::Method) -> ImageAction {
    match method {
        axum::http::Method::POST => ImageAction::Cancel,
        axum::http::Method::DELETE => ImageAction::Delete,
        _ => ImageAction::Read,
    }
}
fn metadata(item: Task) -> Value {
    json!({"id":item.call_id.to_string(),"batch_id":item.batch_id.to_string(),"status":item.state.name(),"expires_at":item.retain_until.to_rfc3339()})
}
async fn task<J: Jobs>(
    State((gate, jobs)): State<(Access, J)>,
    material: Credential,
    Path(id): Path<i64>,
    method: axum::http::Method,
) -> Result<Json<Value>> {
    let inv = material.authenticate(&gate, Scope::Images).await?;
    Ok(Json(metadata(jobs.task(&inv, id, action(method)).await?)))
}
async fn batch<J: Jobs>(
    State((gate, jobs)): State<(Access, J)>,
    material: Credential,
    Path(id): Path<i64>,
    method: axum::http::Method,
) -> Result<Json<Vec<Value>>> {
    let inv = material.authenticate(&gate, Scope::Images).await?;
    Ok(Json(
        jobs.batch(&inv, id, action(method))
            .await?
            .into_iter()
            .map(metadata)
            .collect(),
    ))
}

async fn content<D: Download, const BATCH: bool>(
    State((gate, downloads, slots)): State<(Access, D, Arc<Semaphore>)>,
    material: Credential,
    Path(id): Path<i64>,
) -> Result<Response> {
    let inv = material.authenticate(&gate, Scope::Images).await?;
    send(&downloads, &slots, &inv, id, BATCH).await
}

async fn edit_request<G: Generate>(
    State((generation, access, inflating)): State<(G, Access, InflationLimit)>,
    headers: HeaderMap,
    material: Credential,
    multipart: axum::extract::Multipart,
) -> Result<Response> {
    let body = crate::http::media::images::edit(&inflating, multipart, async |image| {
        generation.clean_edit(image).await.map_err(Error::from)
    })
    .await?;
    generate(&generation, &access, headers, material, body, false).await
}

pub fn routes<G: Generate, J: Jobs, D: Download>(
    access: Access,
    generation: G,
    jobs: J,
    downloads: D,
    slots: Arc<Semaphore>,
    inflating: crate::http::boundary::InflationLimit,
) -> axum::Router {
    use axum::{
        extract::DefaultBodyLimit,
        routing::{get, post},
    };
    let reads = (access.clone(), jobs);
    let download = (access.clone(), downloads, slots);
    let queue = (access.clone(), generation.clone());
    axum::Router::new()
        .route(
            "/v1/images/edits",
            post(edit_request::<G>)
                .with_state((generation.clone(), access.clone(), inflating))
                .layer(DefaultBodyLimit::max(8 * 1024 * 1024 + 16384)),
        )
        .route(
            "/v1/images/generations",
            post(sync::<G>).with_state((generation, access)),
        )
        .route(
            "/v1/images/generations/async",
            post(create).with_state(queue),
        )
        .route(
            "/v1/images/batches/{id}",
            get(batch).delete(batch).with_state(reads.clone()),
        )
        .route(
            "/v1/images/batches/{id}/cancel",
            post(batch).with_state(reads.clone()),
        )
        .route(
            "/v1/images/batches/{id}/content",
            get(content::<D, true>).with_state(download.clone()),
        )
        .route(
            "/v1/images/tasks/{id}",
            get(task).delete(task).with_state(reads.clone()),
        )
        .route("/v1/images/tasks/{id}/cancel", post(task).with_state(reads))
        .route(
            "/v1/images/tasks/{id}/content",
            get(content::<D, false>).with_state(download),
        )
}
