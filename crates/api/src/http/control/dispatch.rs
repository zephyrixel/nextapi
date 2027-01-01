use crate::http::{
    error::{Error, ErrorEnvelope},
    session::Admin,
    write::{authenticated, id, typed_ids},
};
use application::{
    dispatch::{Edit, MemberFactors as SetFactors, Policy, Read},
    write::Failure,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get as route_get, post, put},
};
use gateway::invoke::{PublicRule, valid_public_rules};
use serde::{Deserialize, Serialize};
use std::future::Future;
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ErrorRule {
    cause: String,
    public_status: i32,
    retry_seconds: Option<i32>,
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DispatchView {
    oauth_only: bool,
    antigravity_only: bool,
    // Only an explicit null clears the restriction on a policy replacement.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true)]
    privacy_providers: Option<Vec<String>>,
    revision: String,
    min_margin_bps: i32,
    buffer_bps: i32,
    rules: Vec<ErrorRule>,
}

#[utoipa::path(get,path="/api/v2/admin/groups/{id}/dispatch",tag="dispatch",operation_id="getDispatch",params(("id"=String,Path)),
 responses((status=200,body=DispatchView),(status="default",body=ErrorEnvelope)))]
pub async fn get<S: Read>(
    State(routing): State<S>,
    Admin(_): Admin,
    Path(group): Path<i64>,
) -> Result<Json<DispatchView>> {
    let group = group.try_into().map_err(|_| Error::NotFound)?;
    let p = routing.dispatch_policy(group).await?;
    let rules = routing
        .error_rules(group)
        .await?
        .into_iter()
        .map(|r| ErrorRule {
            cause: r.cause,
            public_status: r.public_status,
            retry_seconds: r.retry_seconds,
        })
        .collect();
    Ok(Json(DispatchView {
        revision: p.revision.to_string(),
        oauth_only: p.oauth_only,
        antigravity_only: p.antigravity_only,
        privacy_providers: p.privacy_providers,
        min_margin_bps: p.min_margin_bps,
        buffer_bps: p.buffer_bps,
        rules,
    }))
}

#[utoipa::path(put,path="/api/v2/admin/groups/{id}/dispatch",tag="dispatch",operation_id="setDispatch",params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=DispatchView,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set<S: Edit, A: Fn(&str) -> bool>(
    State((routing, provider)): State<(S, A)>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<DispatchView>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &headers, Some(group), &body)?;
    let policy = Policy {
        oauth_only: body.oauth_only,
        antigravity_only: body.antigravity_only,
        privacy_providers: body.privacy_providers,
        revision: id(&body.revision)?,
        min_margin_bps: body.min_margin_bps,
        buffer_bps: body.buffer_bps,
    };
    let rules: Vec<_> = body
        .rules
        .into_iter()
        .map(|r| PublicRule {
            cause: r.cause,
            public_status: r.public_status,
            retry_seconds: r.retry_seconds,
        })
        .collect();
    if !policy.valid(provider) || !valid_public_rules(&rules) {
        return Err(Error::InvalidInput);
    }
    routing.update_dispatch(cmd, group, policy, rules).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberFactors {
    user_ids: Vec<String>,
    #[schema(required = true)]
    factor: Option<String>,
}
#[utoipa::path(put,path="/api/v2/admin/groups/{id}/factors",tag="dispatch",operation_id="setMemberFactors",params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=MemberFactors,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn factors<S: SetFactors>(
    State(pricing): State<S>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<MemberFactors>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &headers, Some(group), &body)?;
    if !(1..=100).contains(&body.user_ids.len()) {
        return Err(Error::InvalidInput);
    }
    let factor = body
        .factor
        .as_deref()
        .map(ledger::charge::usd)
        .transpose()
        .map_err(|_| Error::InvalidInput)?;
    pricing
        .update_factors(cmd, group, typed_ids(&body.user_ids)?, factor)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/v2/admin/candidates/rebuild",tag="dispatch",operation_id="rebuildCandidates",
 responses((status=200,content_type="application/json",body=i64),(status="default",body=ErrorEnvelope)))]
pub async fn rebuild<R, F>(State(rebuild): State<R>, Admin(_): Admin) -> Result<Json<i64>>
where
    R: Fn() -> F,
    F: Future<Output = std::result::Result<i64, Failure>>,
{
    Ok(Json(rebuild().await?))
}

pub fn routes<R, E, M, A, B, F>(
    read: R,
    edit: E,
    factors_store: M,
    provider: A,
    rebuild_port: B,
) -> Router
where
    R: Read,
    E: Edit,
    M: SetFactors,
    A: Fn(&str) -> bool + Clone + Send + Sync + 'static,
    B: Fn() -> F + Clone + Send + Sync + 'static,
    F: Future<Output = std::result::Result<i64, Failure>> + Send + 'static,
{
    Router::new()
        .route(
            "/admin/groups/{id}/dispatch",
            route_get(get::<R>)
                .with_state(read)
                .merge(put(set::<E, A>).with_state((edit, provider))),
        )
        .route(
            "/admin/groups/{id}/factors",
            put(factors::<M>).with_state(factors_store),
        )
        .route(
            "/admin/candidates/rebuild",
            post(rebuild::<B, F>).with_state(rebuild_port),
        )
}
