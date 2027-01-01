use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
    images::{self, Generation},
};
use axum::Extension;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct ImageTask {
    id: String,
    batch_id: String,
    grant_id: String,
    model: String,
    status: String,
    expires_at: String,
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchCreate {
    grant_id: String,
    request: Generation,
}
#[derive(Serialize, ToSchema)]
pub struct BatchReference {
    id: String,
}

#[utoipa::path(post,path="/api/v2/images",operation_id="createImages",params(("Idempotency-Key"=String,Header)),request_body=BatchCreate,
 responses((status=202,body=BatchReference),(status="default",body=ErrorEnvelope)))]
pub async fn create(
    State(submission): State<super::BatchSubmission>,
    State(waiting): State<std::sync::Arc<storage::RedisWaitRoom>>,
    User(actor): User,
    Extension(ip): Extension<IpAddr>,
    headers: HeaderMap,
    Json(body): Json<BatchCreate>,
) -> Result<(StatusCode, Json<BatchReference>)> {
    let inv = submission
        .media_jobs
        .owned_grant(actor.id, id(&body.grant_id)?, ip)
        .await?;
    waiting
        .throttle_subject("images", inv.grant.get(), 120)
        .await?;
    let batch = images::submit(&submission, &headers, inv, body.request).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(BatchReference {
            id: batch.to_string(),
        }),
    ))
}
#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in=Query)]
pub struct ImageQuery {
    batch: Option<String>,
}
#[utoipa::path(get,path="/api/v2/images",operation_id="listImages",params(ImageQuery),
 responses((status=200,body=[ImageTask]),(status="default",body=ErrorEnvelope)))]
pub async fn list(
    State(jobs): State<storage::PgMediaJobs>,
    User(actor): User,
    Extension(ip): Extension<IpAddr>,
    Query(q): Query<ImageQuery>,
) -> Result<Json<Vec<ImageTask>>> {
    let rows = jobs
        .images(actor.id, ip, q.batch.as_deref().map(id).transpose()?)
        .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| ImageTask {
                id: r.call_id.to_string(),
                batch_id: r.batch_id.to_string(),
                grant_id: r.grant_id.to_string(),
                model: r.model,
                status: r.state,
                expires_at: r.retain_until.to_rfc3339(),
            })
            .collect(),
    ))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImageOperation {
    CancelBatch,
    DeleteOutput,
    DeleteBatch,
}
#[utoipa::path(post,path="/api/v2/images/{grant}/{id}",operation_id="changeImages",params(("grant"=String,Path),("id"=String,Path)),request_body=ImageOperation,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn change(
    State(jobs): State<storage::PgMediaJobs>,
    User(actor): User,
    Extension(ip): Extension<IpAddr>,
    Path((grant, id)): Path<(i64, i64)>,
    Json(action): Json<ImageOperation>,
) -> Result<StatusCode> {
    use gateway::media::ImageAction;
    let inv = jobs.owned_grant(actor.id, grant, ip).await?;
    match action {
        ImageOperation::CancelBatch => {
            jobs.batch(&inv, id, ImageAction::Cancel).await?;
        }
        ImageOperation::DeleteBatch => {
            jobs.batch(&inv, id, ImageAction::Delete).await?;
        }
        ImageOperation::DeleteOutput => {
            jobs.image(&inv, id, ImageAction::Delete).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/v2/images/{grant}/{id}/{kind}",operation_id="downloadImages",params(("grant"=String,Path),("id"=String,Path),("kind"=String,Path)),
 responses((status=200,content_type="application/octet-stream",body=Vec<u8>),(status="default",body=ErrorEnvelope)))]
pub async fn download(
    State(downloads): State<crate::composition::Downloads>,
    State(jobs): State<storage::PgMediaJobs>,
    User(actor): User,
    Extension(ip): Extension<IpAddr>,
    Path((grant, id, kind)): Path<(i64, i64, String)>,
) -> Result<Response> {
    let inv = jobs.owned_grant(actor.id, grant, ip).await?;
    let batch = match kind.as_str() {
        "archive" => true,
        "content" => false,
        _ => return Err(ErrorCode::NotFound),
    };
    images::download(&downloads, &jobs, &inv, id, batch).await
}
