use super::state::{Entitlements, HardLimits, Rebuild, Reconciliation, UserSignals};
use crate::http::{common::*, dto::*};
use storage::pg::entitlements::LimitScope;

#[utoipa::path(get,path="/api/v2/admin/reconciliation",operation_id="reconcile",
 responses((status=200,body=Page<BalanceCheck>),(status="default",body=ErrorEnvelope)))]
pub async fn reconcile(
    State(Reconciliation(checks)): State<Reconciliation>,
    User(actor): User,
) -> Result<Json<Page<BalanceCheck>>> {
    actor.require("reconcile")?;
    let rows = checks.reconcile(&actor).await?;
    Ok(page(rows.into_iter().map(|row| BalanceCheck {
        owner_id: row.owner_id.to_string(),
        booked: row.booked,
        held: row.held,
        expected_booked: row.expected_booked,
        expected_held: row.expected_held,
        matched: row.matched,
        currency: "USD".into(),
    })))
}

#[utoipa::path(post,path="/api/v2/admin/wallets/{id}/rebuild",operation_id="rebuildWallet",
 params(("id"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn rebuild(
    State(Rebuild(repairs)): State<Rebuild>,
    Admin(actor): Admin,
    Path(owner): Path<i64>,
    headers: HeaderMap,
) -> Result<Json<Reference>> {
    let cmd = command(&actor, &headers, "rebuild", None, &owner)?;
    let result = repairs.rebuild(cmd, owner).await?;
    Ok(Json(Reference {
        id: result.to_string(),
        revision: "1".into(),
    }))
}

#[utoipa::path(post,path="/api/v2/admin/operations/archive",operation_id="archiveOperations",
 params(("Idempotency-Key"=String,Header),("until"=String,Query)),
 responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn archive(
    State(Rebuild(repairs)): State<Rebuild>,
    Admin(actor): Admin,
    Query(q): Query<Until>,
    headers: HeaderMap,
) -> Result<Json<Reference>> {
    let cmd = command(&actor, &headers, "archive", None, &q.until)?;
    let result = repairs.archive(cmd, instant(&q.until)?).await?;
    Ok(Json(Reference {
        id: result.to_string(),
        revision: "1".into(),
    }))
}
#[derive(serde::Deserialize)]
pub struct Until {
    until: String,
}

#[utoipa::path(get,path="/api/v2/notices",operation_id="listNotices",
 responses((status=200,body=Page<Notice>),(status="default",body=ErrorEnvelope)))]
pub async fn notices(
    State(UserSignals(signals)): State<UserSignals>,
    User(actor): User,
) -> Result<Json<Page<Notice>>> {
    Ok(page(
        signals
            .notices(actor.id.try_into()?)
            .await?
            .into_iter()
            .map(|n| Notice {
                id: n.id.to_string(),
                call_id: n.call_id.to_string(),
                kind: n.kind,
                created_at: n.created_at.to_rfc3339(),
            }),
    ))
}

#[utoipa::path(get,path="/api/v2/admin/reconciliation/windows",operation_id="reconcileWindows",
 responses((status=200,body=Page<WindowCheck>),(status="default",body=ErrorEnvelope)))]
pub async fn windows(
    State(Reconciliation(checks)): State<Reconciliation>,
    User(actor): User,
) -> Result<Json<Page<WindowCheck>>> {
    actor.require("reconcile")?;
    Ok(page(checks.window_checks(&actor).await?.into_iter().map(
        |w| WindowCheck {
            id: w.id.to_string(),
            scope: w.scope_kind,
            dimension: w.dimension,
            used: w.used,
            held: w.held,
            expected_used: w.expected_used,
            expected_held: w.expected_held,
            matched: w.matched,
        },
    )))
}

#[utoipa::path(post,path="/api/v2/admin/windows/{id}/rebuild",operation_id="rebuildWindow",
 params(("id"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn rebuild_window(
    State(Rebuild(repairs)): State<Rebuild>,
    Admin(actor): Admin,
    Path(window): Path<i64>,
    headers: HeaderMap,
) -> Result<Json<Reference>> {
    let cmd = command(&actor, &headers, "rebuild_window", None, &window)?;
    let id = repairs.rebuild_window(cmd, window).await?;
    Ok(Json(Reference {
        id: id.to_string(),
        revision: "1".into(),
    }))
}

#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/limits/{limit}/reset",operation_id="resetAccountLimit",
 params(("id"=String,Path),("limit"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn reset_account_limit(
    State(HardLimits(limits)): State<HardLimits>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Path((account, previous)): Path<(i64, i64)>,
) -> Result<Json<Reference>> {
    let cmd = command(
        &actor,
        &headers,
        "reset_account_limit",
        None,
        &(account, previous),
    )?;
    let next = limits
        .reset_account_limit(
            cmd,
            account.try_into().map_err(|_| ErrorCode::NotFound)?,
            previous,
        )
        .await?;
    Ok(Json(Reference {
        id: next.to_string(),
        revision: "1".into(),
    }))
}

#[utoipa::path(post,path="/api/v2/admin/limits",operation_id="createLimit",
 params(("Idempotency-Key"=String,Header)),request_body=HardLimit,
 responses((status=201,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn create_limit(
    State(HardLimits(limits)): State<HardLimits>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<HardLimit>,
) -> Result<(StatusCode, Json<Reference>)> {
    let cmd = command(&actor, &headers, "create_limit", None, &body)?;
    let scope = match body.scope_kind.as_str() {
        "invocation" => LimitScope::Invocation(typed_id(&body.scope_id)?),
        "account" => LimitScope::Account(typed_id(&body.scope_id)?),
        "platform" => LimitScope::Platform(typed_id(&body.scope_id)?),
        _ => return Err(ErrorCode::InvalidInput),
    };
    let limit = limits
        .add_limit(cmd, scope, &body.period, &amount(body.ceiling)?)
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(Reference {
            id: limit.to_string(),
            revision: "1".into(),
        }),
    ))
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct AccountLimit {
    id: String,
    period: String,
    ceiling: Money,
}

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}/limits",operation_id="accountLimits",
params(("id"=String,Path)),responses((status=200,body=Vec<AccountLimit>),(status="default",body=ErrorEnvelope)))]
pub async fn account_limits(
    State(Entitlements(entitlements)): State<Entitlements>,
    Admin(_): Admin,
    Path(account): Path<i64>,
) -> Result<Json<Vec<AccountLimit>>> {
    Ok(Json(
        entitlements
            .account_limits(account.try_into()?)
            .await?
            .into_iter()
            .map(|(id, period, ceiling)| AccountLimit {
                id: id.to_string(),
                period,
                ceiling: money(ceiling),
            })
            .collect(),
    ))
}
