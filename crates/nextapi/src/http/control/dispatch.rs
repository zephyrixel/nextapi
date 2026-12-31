use super::state::{Models, Pricing, Routing, RoutingAdmin};
use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use serde::{Deserialize, Serialize};
use storage::pg::dispatch::{DispatchPolicy, PublicRule};
use utoipa::ToSchema;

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

#[utoipa::path(get,path="/api/v2/admin/groups/{id}/dispatch",operation_id="getDispatch",params(("id"=String,Path)),
 responses((status=200,body=DispatchView),(status="default",body=ErrorEnvelope)))]
pub async fn get(
    State(Routing(routing)): State<Routing>,
    Admin(_): Admin,
    Path(group): Path<i64>,
) -> Result<Json<DispatchView>> {
    let group = group.try_into().map_err(|_| ErrorCode::NotFound)?;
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

#[utoipa::path(put,path="/api/v2/admin/groups/{id}/dispatch",operation_id="setDispatch",params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=DispatchView,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set(
    State(RoutingAdmin(routing)): State<RoutingAdmin>,
    State(Models(model_routes)): State<Models>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<DispatchView>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &headers, "dispatch", Some(group), &body)?;
    const CAUSES: [&str; 8] = [
        "no_candidate",
        "model_permission",
        "authorization",
        "upstream_limit",
        "deadline",
        "unavailable",
        "connect",
        "open",
    ];
    if !(0..=10000).contains(&body.min_margin_bps)
        || !(0..=10000 - body.min_margin_bps).contains(&body.buffer_bps)
        || body.rules.len() > 8
    {
        return Err(ErrorCode::InvalidInput);
    }
    let mut causes = std::collections::BTreeSet::new();
    for rule in &body.rules {
        if !CAUSES.contains(&rule.cause.as_str())
            || !causes.insert(rule.cause.as_str())
            || ![422, 429, 502, 503, 504].contains(&rule.public_status)
            || rule.retry_seconds.is_some_and(|seconds| {
                !(1..=3600).contains(&seconds) || ![429, 503].contains(&rule.public_status)
            })
        {
            return Err(ErrorCode::InvalidInput);
        }
    }
    if let Some(names) = &body.privacy_providers {
        let mut seen = std::collections::BTreeSet::new();
        if names.len() > 128
            || names.iter().any(|name| {
                !seen.insert(name)
                    || model_routes
                        .providers()
                        .and_then(|c| c.get(name))
                        .and_then(|p| p.upstream())
                        .is_none()
            })
        {
            return Err(ErrorCode::InvalidInput);
        }
    }
    let policy = DispatchPolicy {
        oauth_only: body.oauth_only,
        antigravity_only: body.antigravity_only,
        privacy_providers: body.privacy_providers,
        revision: id(&body.revision)?,
        min_margin_bps: body.min_margin_bps,
        buffer_bps: body.buffer_bps,
    };
    let rules = body
        .rules
        .into_iter()
        .map(|r| PublicRule {
            cause: r.cause,
            public_status: r.public_status,
            retry_seconds: r.retry_seconds,
        })
        .collect();
    routing.update_dispatch(cmd, policy, rules).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberFactors {
    user_ids: Vec<String>,
    #[schema(required = true)]
    factor: Option<String>,
}
#[utoipa::path(put,path="/api/v2/admin/groups/{id}/factors",operation_id="setMemberFactors",params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=MemberFactors,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn factors(
    State(Pricing(pricing)): State<Pricing>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<MemberFactors>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &headers, "price_factor", Some(group), &body)?;
    if !(1..=100).contains(&body.user_ids.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    let factor = body
        .factor
        .as_deref()
        .map(ledger::charge::usd)
        .transpose()
        .map_err(|_| ErrorCode::InvalidInput)?;
    pricing
        .update_factors(cmd, typed_ids(&body.user_ids)?, factor)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/v2/admin/candidates/rebuild",operation_id="rebuildCandidates",
 responses((status=200,content_type="application/json",body=i64),(status="default",body=ErrorEnvelope)))]
pub async fn rebuild(State(app): State<Services>, Admin(_): Admin) -> Result<Json<i64>> {
    Ok(Json(app.dispatch.refresh_candidates(true).await?))
}
