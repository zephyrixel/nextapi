//! Authorization leases, manual probes and scheduled refreshes.
use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use application::catalog::Read as _;
use core_types::AccountId;
use runtime::checks::{Check, Checks};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct Health {
    status: String,
    expires_at: String,
    checked_at: Option<String>,
}

impl From<storage::pg::oauth::Status> for Health {
    fn from(state: storage::pg::oauth::Status) -> Self {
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
    State(reports): State<storage::PgAccountReports>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<AuthorizationStatus>> {
    let (state, pauses) = reports
        .authorization_status(id.try_into().map_err(|_| ErrorCode::NotFound)?)
        .await?;
    Ok(Json(AuthorizationStatus {
        health: Health {
            status: state.health,
            expires_at: state.expires_at.to_rfc3339(),
            checked_at: state.checked_at.map(|t| t.to_rfc3339()),
        },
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

#[derive(Clone)]
pub(crate) struct Outbound {
    pub(crate) config: crate::integrations::Configured,
    pub(crate) egress: storage::PgAccountEgress,
    pub(crate) routes: storage::ProxyRoutes,
}

#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/health",operation_id="checkAccount",
    params(("id"=String,Path)),responses((status=200,body=Health),(status="default",body=ErrorEnvelope)))]
pub async fn check(
    State(runner): State<Checks>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Health>> {
    Ok(Json(runner.supervise(id, Check::Probe).await?.into()))
}
#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/refresh",operation_id="refreshAccount",
    params(("id"=String,Path)),responses((status=200,body=Health),(status="default",body=ErrorEnvelope)))]
pub async fn refresh(
    State(runner): State<Checks>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Health>> {
    Ok(Json(runner.supervise(id, Check::Refresh).await?.into()))
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RefreshBatch {
    account_ids: Vec<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RefreshResult {
    Checked {
        account_id: String,
        health: Health,
    },
    Rejected {
        account_id: String,
        error: ErrorCode,
    },
}

#[utoipa::path(post,path="/api/v2/admin/accounts/refresh",operation_id="refreshAccounts",
    request_body=RefreshBatch, responses((status=200,body=Vec<RefreshResult>),(status="default",body=ErrorEnvelope)))]
pub async fn refresh_batch(
    State(runner): State<Checks>,
    Admin(_): Admin,
    Json(batch): Json<RefreshBatch>,
) -> Result<Json<Vec<RefreshResult>>> {
    if !(1..=16).contains(&batch.account_ids.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    let ids = typed_ids::<AccountId>(&batch.account_ids)?;
    if ids.iter().collect::<std::collections::BTreeSet<_>>().len() != ids.len() {
        return Err(ErrorCode::InvalidInput);
    }
    let mut results = Vec::with_capacity(ids.len());
    for group in ids.chunks(4) {
        let mut checks = Vec::new();
        for &account in group {
            checks.push((
                account.get().to_string(),
                runner.spawn(account, Check::Refresh),
            ));
        }
        for (account_id, check) in checks {
            results.push(match check.await.map_err(|_| ErrorCode::Unavailable)? {
                Ok(health) => RefreshResult::Checked {
                    account_id,
                    health: health.into(),
                },
                Err(error) => RefreshResult::Rejected {
                    account_id,
                    error: error.into(),
                },
            });
        }
    }
    Ok(Json(results))
}

#[utoipa::path(delete,path="/api/v2/admin/accounts/{id}/authorization",operation_id="disconnectAccount",
    params(("id"=String,Path)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn disconnect(
    State(bindings): State<storage::PgAccountBindings>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    bindings
        .revoke_authorization(
            actor.id.try_into()?,
            actor.revision,
            id.try_into().map_err(|_| ErrorCode::NotFound)?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    provider: String,
    material: providers::DirectGrant,
}

/// The same account, session, revision and egress fences as an OAuth callback.
/// Validate the new material before replacing a functioning authorization.
pub async fn bind_direct(
    State((bindings, catalog, outbound)): State<(
        storage::PgAccountBindings,
        storage::PgCatalog,
        Outbound,
    )>,
    Admin(_): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(binding): Json<Binding>,
) -> Result<StatusCode> {
    let config = outbound.config.as_deref().ok_or(ErrorCode::NotFound)?;
    let provider = config
        .connections
        .oauth
        .get(&binding.provider)
        .ok_or(ErrorCode::NotFound)?;
    let platform = provider.upstream().ok_or(ErrorCode::Unsatisfied)?;
    let account = id.try_into().map_err(|_| ErrorCode::Unsatisfied)?;
    if !catalog
        .accounts(Some(account))
        .await?
        .iter()
        .any(|a| a.enabled && a.direct && a.platform == platform)
    {
        return Err(ErrorCode::Unsatisfied);
    }
    let session = session_digest(&headers)?;
    let tokens = provider.material(binding.material)?;
    let policy = outbound.egress.egress(account).await?;
    config
        .connections
        .routed(&outbound.routes, provider, &policy)
        .await?
        .0
        .check(&tokens)
        .await?;
    let sealed = config.sealing.seal(
        format!("{id}/{}", provider.namespace()).as_bytes(),
        serde_json::to_vec(&tokens).map_err(|_| ErrorCode::InvalidInput)?,
    )?;
    bindings
        .authorize_account(
            &session,
            platform,
            account,
            &binding.provider,
            &sealed,
            tokens.expires_at.ok_or(ErrorCode::InvalidInput)?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
