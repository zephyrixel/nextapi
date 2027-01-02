use super::{
    Arc, Download, Error, Generate, Generation, HeaderMap, Jobs, Json, Path, Response, Result,
    Semaphore, State, StatusCode,
};
use crate::http::{error::ErrorEnvelope, session::User, write::id};
use application::write::Failure;
use axum::Extension;
use axum::extract::Query;
use gateway::chat::Invocation;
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
pub async fn create<G: Generate, F, T>(
    State((submission, authorize)): State<(G, F)>,
    User(actor): User,
    Extension(ip): Extension<IpAddr>,
    headers: HeaderMap,
    Json(body): Json<BatchCreate>,
) -> Result<(StatusCode, Json<BatchReference>)>
where
    F: Fn(i64, i64, IpAddr) -> T + Send + Sync,
    T: Future<Output = Result<Invocation, Failure>> + Send,
{
    let inv = authorize(actor.id, id(&body.grant_id)?, ip).await?;
    let batch = super::submit(&submission, &headers, inv, body.request).await?;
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
pub async fn list<J: Jobs>(
    State(jobs): State<J>,
    User(actor): User,
    Extension(ip): Extension<IpAddr>,
    Query(q): Query<ImageQuery>,
) -> Result<Json<Vec<ImageTask>>> {
    let rows = jobs
        .list(actor.id, ip, q.batch.as_deref().map(id).transpose()?)
        .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| ImageTask {
                id: r.task.call_id.to_string(),
                batch_id: r.task.batch_id.to_string(),
                grant_id: r.grant_id.to_string(),
                model: r.model,
                status: r.task.state.name().into(),
                expires_at: r.task.retain_until.to_rfc3339(),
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
pub async fn change<J: Jobs>(
    State(jobs): State<J>,
    User(actor): User,
    Extension(ip): Extension<IpAddr>,
    Path((grant, id)): Path<(i64, i64)>,
    Json(action): Json<ImageOperation>,
) -> Result<StatusCode> {
    use gateway::media::ImageAction;
    let inv = jobs.owner(actor.id, grant, ip).await?;
    match action {
        ImageOperation::CancelBatch => {
            jobs.batch(&inv, id, ImageAction::Cancel).await?;
        }
        ImageOperation::DeleteBatch => {
            jobs.batch(&inv, id, ImageAction::Delete).await?;
        }
        ImageOperation::DeleteOutput => {
            jobs.task(&inv, id, ImageAction::Delete).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/v2/images/{grant}/{id}/{kind}",operation_id="downloadImages",params(("grant"=String,Path),("id"=String,Path),("kind"=String,Path)),
 responses((status=200,content_type="application/octet-stream",body=Vec<u8>),(status="default",body=ErrorEnvelope)))]
pub async fn download<J: Jobs, D: Download>(
    State((downloads, jobs, slots)): State<(D, J, Arc<Semaphore>)>,
    User(actor): User,
    Extension(ip): Extension<IpAddr>,
    Path((grant, id, kind)): Path<(i64, i64, String)>,
) -> Result<Response> {
    let inv = jobs.owner(actor.id, grant, ip).await?;
    let batch = match kind.as_str() {
        "archive" => true,
        "content" => false,
        _ => return Err(Error::NotFound),
    };
    super::send(&downloads, &slots, &inv, id, batch).await
}

pub fn routes<J: Jobs, G: Generate, D: Download, F, T>(
    jobs: J,
    generation: G,
    downloads: D,
    slots: Arc<Semaphore>,
    authorize: F,
) -> axum::Router
where
    F: Fn(i64, i64, IpAddr) -> T + Clone + Send + Sync + 'static,
    T: Future<Output = Result<Invocation, Failure>> + Send + 'static,
{
    use axum::routing::{get, post};
    axum::Router::new()
        .route(
            "/images",
            get(list::<J>)
                .with_state(jobs.clone())
                .merge(post(create::<G, F, T>).with_state((generation, authorize))),
        )
        .route(
            "/images/{grant}/{id}",
            post(change::<J>).with_state(jobs.clone()),
        )
        .route(
            "/images/{grant}/{id}/{kind}",
            get(download::<J, D>).with_state((downloads, jobs, slots)),
        )
}
