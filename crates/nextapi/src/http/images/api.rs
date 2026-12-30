//! Credential-authenticated inference endpoints.
use super::{Generation, download, submit};
use crate::http::{common::*, dto::ErrorCode, inference::Credential};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use storage::pg::jobs::{Image, ImageAction};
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
        let job = app.store.image(&inv, batch, ImageAction::Read).await?;
        match job.state.as_str() {
            "sending" | "queued" => continue,
            "completed" => {
                let _slot = app
                    .downloads
                    .try_acquire()
                    .map_err(|_| ErrorCode::Capacity)?;
                let image = app.store.image(&inv, batch, ImageAction::Content).await?;
                let data = STANDARD.encode(image.output.ok_or(ErrorCode::NotFound)?);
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
        app.store.image(&inv, id, action(method)).await?,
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
        app.store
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
