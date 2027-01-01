//! Credential-authenticated inference endpoints.
use super::{Generation, download, submit};
use crate::http::inference::InvocationCredential as _;
use crate::http::{common::*, dto::ErrorCode, inference::Credential};
use gateway::media::ImageAction;
use serde_json::{Value, json};
use storage::pg::jobs::Image;

#[derive(Clone)]
pub(crate) struct GenerationRequest {
    pub(crate) batch: super::BatchSubmission,
    pub(crate) access: super::super::inference::InvocationAccess,
    pub(crate) downloads: runtime::media::images::Downloads,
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

pub(in crate::http) async fn generate(
    generation: GenerationRequest,
    headers: HeaderMap,
    material: Credential,
    body: Generation,
    tool: bool,
) -> Result<Response> {
    if body.n.unwrap_or(1) != 1 || generation.batch.transport.as_ref().is_none() {
        return Err(ErrorCode::Unsatisfied);
    }
    let inv = material
        .authenticate(&generation.access, "images", 120)
        .await?;
    let batch = submit(&generation.batch, &headers, inv.clone(), body).await?;
    let data = generation
        .downloads
        .wait(&generation.batch.jobs, &inv, batch, &generation.shutdown)
        .await?;
    Ok(api::http::media::images::generated(batch, data, tool))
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
        runtime::media::images::Downloads,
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
        runtime::media::images::Downloads,
        storage::PgMediaJobs,
    )>,
    material: Credential,
    Path(id): Path<i64>,
) -> Result<Response> {
    let inv = material.authenticate(&gate, "images", 120).await?;
    download(&downloads, &jobs, &inv, id, true).await
}

pub(in crate::http) async fn edit(
    State((generation, inflating)): State<(GenerationRequest, api::http::boundary::InflationLimit)>,
    headers: HeaderMap,
    material: Credential,
    multipart: axum::extract::Multipart,
) -> Result<Response> {
    let body = api::http::media::images::edit(&inflating, multipart, async |image| {
        runtime::media::images::clean_edit(image)
            .await
            .map_err(super::super::common::media_error)
    })
    .await?;
    generate(generation, headers, material, body, false).await
}

pub(in crate::http) fn routes(
    generation: GenerationRequest,
    inflating: api::http::boundary::InflationLimit,
) -> axum::Router {
    use axum::{
        extract::DefaultBodyLimit,
        routing::{get, post},
    };
    let reads = (generation.access.clone(), generation.batch.jobs.clone());
    let download = (
        generation.access.clone(),
        generation.downloads.clone(),
        generation.batch.jobs.clone(),
    );
    let queue = (generation.access.clone(), generation.batch.clone());
    axum::Router::new()
        .route(
            "/v1/images/edits",
            post(edit)
                .with_state((generation.clone(), inflating))
                .layer(DefaultBodyLimit::max(8 * 1024 * 1024 + 16384)),
        )
        .route("/v1/images/generations", post(sync).with_state(generation))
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
            get(archive).with_state(download.clone()),
        )
        .route(
            "/v1/images/tasks/{id}",
            get(task).delete(task).with_state(reads.clone()),
        )
        .route("/v1/images/tasks/{id}/cancel", post(task).with_state(reads))
        .route(
            "/v1/images/tasks/{id}/content",
            get(content).with_state(download),
        )
}
