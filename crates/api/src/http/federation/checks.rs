use crate::http::{
    Operation,
    error::{Error, ErrorEnvelope},
    session::{Admin, session_digest},
    write::typed_ids,
};
use application::resources::{BatchResults, Direct};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, get, post, put},
};
use core_types::AccountId;
use pool::resources::checks::{Mode as Check, Status};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
type Result<T> = std::result::Result<T, Error>;
type Report = Operation<AccountId, (Status, Vec<pool::resources::checks::ModelPause>)>;
type Supervise = Operation<(i64, Check), Status>;
type Revoke = Operation<(core_types::UserId, i64, AccountId), ()>;
#[derive(Serialize, ToSchema)]
pub struct Health {
    status: String,
    expires_at: String,
    checked_at: Option<String>,
}

impl From<Status> for Health {
    fn from(state: Status) -> Self {
        Self {
            status: state.health,
            expires_at: state.expires_at.to_rfc3339(),
            checked_at: state.checked_at.map(|at| at.to_rfc3339()),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct AuthorizationStatus {
    health: Health,
    pauses: Vec<ModelPause>,
}

#[derive(Serialize, ToSchema)]
pub struct ModelPause {
    model: String,
    reason: String,
    retry_at: Option<String>,
}

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}/authorization",operation_id="authorizationStatus",
    params(("id"=String,Path)),responses((status=200,body=AuthorizationStatus),(status="default",body=ErrorEnvelope)))]
pub async fn status(
    State(reports): State<Report>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<AuthorizationStatus>> {
    let (state, pauses) = reports(id.try_into().map_err(|_| Error::NotFound)?).await?;
    Ok(Json(AuthorizationStatus {
        health: state.into(),
        pauses: pauses
            .into_iter()
            .map(|p| ModelPause {
                model: p.model,
                reason: p.reason,
                retry_at: p.retry_at.map(|t| t.to_rfc3339()),
            })
            .collect(),
    }))
}

#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/health",operation_id="checkAccount",
    params(("id"=String,Path)),responses((status=200,body=Health),(status="default",body=ErrorEnvelope)))]
pub async fn check(
    State(runner): State<Supervise>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Health>> {
    Ok(Json(runner((id, Check::Probe)).await?.into()))
}
#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/refresh",operation_id="refreshAccount",
    params(("id"=String,Path)),responses((status=200,body=Health),(status="default",body=ErrorEnvelope)))]
pub async fn refresh(
    State(runner): State<Supervise>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Health>> {
    Ok(Json(runner((id, Check::Refresh)).await?.into()))
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RefreshBatch {
    account_ids: Vec<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RefreshResult {
    Checked { account_id: String, health: Health },
    Rejected { account_id: String, error: Error },
}

#[utoipa::path(post,path="/api/v2/admin/accounts/refresh",operation_id="refreshAccounts",
    request_body=RefreshBatch, responses((status=200,body=Vec<RefreshResult>),(status="default",body=ErrorEnvelope)))]
pub async fn refresh_batch(
    State(runner): State<Operation<Vec<AccountId>, BatchResults>>,
    Admin(_): Admin,
    Json(batch): Json<RefreshBatch>,
) -> Result<Json<Vec<RefreshResult>>> {
    let ids = typed_ids(&batch.account_ids)?;
    let results = runner(ids)
        .await?
        .into_iter()
        .map(|(account, result)| {
            let account_id = account.get().to_string();
            match result {
                Ok(health) => RefreshResult::Checked {
                    account_id,
                    health: health.into(),
                },
                Err(error) => RefreshResult::Rejected {
                    account_id,
                    error: error.into(),
                },
            }
        })
        .collect();
    Ok(Json(results))
}

#[utoipa::path(delete,path="/api/v2/admin/accounts/{id}/authorization",operation_id="disconnectAccount",
    params(("id"=String,Path)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn disconnect(
    State(bindings): State<Revoke>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    bindings((
        actor.id.try_into()?,
        actor.revision,
        id.try_into().map_err(|_| Error::NotFound)?,
    ))
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    provider: String,
    material: serde_json::Value,
}

/// The same account, session, revision and egress fences as an OAuth callback.
/// Validate the new material before replacing a functioning authorization.
pub async fn bind_direct(
    State(bind): State<Operation<Direct, ()>>,
    Admin(_): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(binding): Json<Binding>,
) -> Result<StatusCode> {
    bind(Direct {
        id,
        provider: binding.provider,
        material: binding.material,
        session: session_digest(&headers)?,
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes(
    supervise: Supervise,
    batch: Operation<Vec<AccountId>, BatchResults>,
    report: Report,
    revoke: Revoke,
    bind: Operation<Direct, ()>,
) -> Router {
    Router::new()
        .route(
            "/admin/accounts/{id}/health",
            post(check).with_state(supervise.clone()),
        )
        .route(
            "/admin/accounts/refresh",
            post(refresh_batch).with_state(batch),
        )
        .route(
            "/admin/accounts/{id}/refresh",
            post(refresh).with_state(supervise),
        )
        .route(
            "/admin/accounts/{id}/authorization",
            get(status)
                .with_state(report)
                .merge(put(bind_direct).with_state(bind))
                .merge(delete(disconnect).with_state(revoke)),
        )
}
