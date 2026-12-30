//! The simulation exposes a single asynchronous image, with a separate
//! price and authenticated result endpoint. Prompts are never persisted.
use super::{common::*, dto::ErrorCode, inference::Credential};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use storage::pg::jobs::ImageAction;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Generation {
    model: String,
    prompt: String,
}

pub async fn create(
    State(app): State<Services>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Generation>,
) -> Result<(StatusCode, Json<Value>)> {
    let inv = material.authenticate(&app, "images", 120).await?;
    if body.prompt.trim().is_empty()
        || body.prompt.len() > 4096
        || body.prompt.chars().any(char::is_control)
    {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = command(
        inv.user.get(),
        &headers,
        "generate_image",
        None,
        &(inv.grant.get(), &body),
    )?;
    let task = app.store.enqueue_image(cmd, inv, text(body.model)?).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id":task.to_string()}))))
}

pub async fn task(
    State(app): State<Services>,
    material: Credential,
    Path(id): Path<i64>,
    method: axum::http::Method,
) -> Result<Json<Value>> {
    let inv = material.authenticate(&app, "images", 120).await?;
    let action = match method {
        axum::http::Method::POST => ImageAction::Cancel,
        axum::http::Method::DELETE => ImageAction::Delete,
        _ => ImageAction::Read,
    };
    let task = app.store.image(&inv, id, action).await?;
    Ok(Json(
        json!({"id":task.call_id.to_string(),"status":task.state,"expires_at":task.retain_until.to_rfc3339()}),
    ))
}

pub async fn content(
    State(app): State<Services>,
    material: Credential,
    Path(id): Path<i64>,
) -> Result<Response> {
    let inv = material.authenticate(&app, "images", 120).await?;
    let task = app.store.image(&inv, id, ImageAction::Content).await?;
    let bytes = task.output.ok_or(ErrorCode::NotFound)?;
    Ok((
        [
            ("content-type", "image/svg+xml"),
            ("content-security-policy", "default-src 'none'; sandbox"),
        ],
        bytes,
    )
        .into_response())
}
