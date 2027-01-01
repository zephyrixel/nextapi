use crate::http::{
    dto::{Money, Reference, parse_instant, usd_amount},
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{Admin, User},
    write,
};
use application::{
    finance::{AccountLimits, Archive, Limits, Reconciliation, Repair},
    notifications::Notices,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use ledger::reconciliation::LimitScope;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BalanceCheck {
    pub owner_id: String,
    pub currency: String,
    pub booked: String,
    pub held: String,
    pub expected_booked: String,
    pub expected_held: String,
    pub matched: bool,
}

#[derive(Serialize, ToSchema)]
pub struct WindowCheck {
    pub id: String,
    pub scope: String,
    pub dimension: String,
    pub used: String,
    pub held: String,
    pub expected_used: String,
    pub expected_held: String,
    pub matched: bool,
}

#[derive(Serialize, ToSchema)]
pub struct Notice {
    pub id: String,
    pub call_id: String,
    pub kind: String,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HardLimit {
    pub scope_kind: String,
    pub scope_id: String,
    pub period: String,
    pub ceiling: Money,
}

#[utoipa::path(get,path="/api/v2/admin/reconciliation",operation_id="reconcile", tag="finance",
 responses((status=200,body=Page<BalanceCheck>),(status="default",body=ErrorEnvelope)))]
pub async fn reconcile<S: Reconciliation>(
    State(checks): State<S>,
    User(actor): User,
) -> Result<Json<Page<BalanceCheck>>> {
    actor.require("reconcile").map_err(|_| Error::Forbidden)?;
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

#[utoipa::path(post,path="/api/v2/admin/wallets/{id}/rebuild",operation_id="rebuildWallet", tag="finance",
 params(("id"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn rebuild<S: Repair>(
    State(repairs): State<S>,
    Admin(actor): Admin,
    Path(owner): Path<i64>,
    headers: HeaderMap,
) -> Result<Json<Reference>> {
    let cmd = write::authenticated(&actor, &headers, None, &owner)?;
    let result = repairs.rebuild(cmd, owner).await?;
    Ok(Json(Reference {
        id: result.to_string(),
        revision: "1".into(),
    }))
}

#[utoipa::path(post,path="/api/v2/admin/operations/archive",operation_id="archiveOperations", tag="finance",
 params(("Idempotency-Key"=String,Header),("until"=String,Query)),
 responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn archive<S: Archive>(
    State(repairs): State<S>,
    Admin(actor): Admin,
    Query(q): Query<Until>,
    headers: HeaderMap,
) -> Result<Json<Reference>> {
    let cmd = write::authenticated(&actor, &headers, None, &q.until)?;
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

#[utoipa::path(get,path="/api/v2/notices",operation_id="listNotices", tag="finance",
 responses((status=200,body=Page<Notice>),(status="default",body=ErrorEnvelope)))]
pub async fn notices<S: Notices>(
    State(signals): State<S>,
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

#[utoipa::path(get,path="/api/v2/admin/reconciliation/windows",operation_id="reconcileWindows", tag="finance",
 responses((status=200,body=Page<WindowCheck>),(status="default",body=ErrorEnvelope)))]
pub async fn windows<S: Reconciliation>(
    State(checks): State<S>,
    User(actor): User,
) -> Result<Json<Page<WindowCheck>>> {
    actor.require("reconcile").map_err(|_| Error::Forbidden)?;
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

#[utoipa::path(post,path="/api/v2/admin/windows/{id}/rebuild",operation_id="rebuildWindow", tag="finance",
 params(("id"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn rebuild_window<S: Repair>(
    State(repairs): State<S>,
    Admin(actor): Admin,
    Path(window): Path<i64>,
    headers: HeaderMap,
) -> Result<Json<Reference>> {
    let cmd = write::authenticated(&actor, &headers, None, &window)?;
    let id = repairs.rebuild_window(cmd, window).await?;
    Ok(Json(Reference {
        id: id.to_string(),
        revision: "1".into(),
    }))
}

#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/limits/{limit}/reset",operation_id="resetAccountLimit", tag="finance",
 params(("id"=String,Path),("limit"=String,Path),("Idempotency-Key"=String,Header)),
 responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn reset_account_limit<S: Limits>(
    State(limits): State<S>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Path((account, previous)): Path<(i64, i64)>,
) -> Result<Json<Reference>> {
    let cmd = write::authenticated(&actor, &headers, None, &(account, previous))?;
    let next = limits
        .reset_account_limit(
            cmd,
            account.try_into().map_err(|_| Error::NotFound)?,
            previous,
        )
        .await?;
    Ok(Json(Reference {
        id: next.to_string(),
        revision: "1".into(),
    }))
}

#[utoipa::path(post,path="/api/v2/admin/limits",operation_id="createLimit", tag="finance",
 params(("Idempotency-Key"=String,Header)),request_body=HardLimit,
 responses((status=201,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn create_limit<S: Limits>(
    State(limits): State<S>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<HardLimit>,
) -> Result<(StatusCode, Json<Reference>)> {
    let cmd = write::authenticated(&actor, &headers, None, &body)?;
    let scope = match body.scope_kind.as_str() {
        "invocation" => LimitScope::Invocation(write::id(&body.scope_id)?.try_into()?),
        "account" => LimitScope::Account(write::id(&body.scope_id)?.try_into()?),
        "platform" => LimitScope::Platform(write::id(&body.scope_id)?.try_into()?),
        _ => return Err(Error::InvalidInput),
    };
    let limit = limits
        .add_limit(cmd, scope, &body.period, &usd_amount(body.ceiling)?)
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

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}/limits",operation_id="accountLimits", tag="finance",
params(("id"=String,Path)),responses((status=200,body=Vec<AccountLimit>),(status="default",body=ErrorEnvelope)))]
pub async fn account_limits<S: AccountLimits>(
    State(entitlements): State<S>,
    Admin(_): Admin,
    Path(account): Path<i64>,
) -> Result<Json<Vec<AccountLimit>>> {
    Ok(Json(
        entitlements
            .account_limits(account.try_into()?)
            .await?
            .into_iter()
            .map(|limit| AccountLimit {
                id: limit.id.to_string(),
                period: limit.period,
                ceiling: Money {
                    amount: limit.ceiling,
                    currency: "USD".into(),
                },
            })
            .collect(),
    ))
}

fn page<T>(items: impl IntoIterator<Item = T>) -> Json<Page<T>> {
    Json(items.into_iter().collect())
}

fn instant(value: &str) -> Result<chrono::DateTime<chrono::Utc>> {
    parse_instant(value)?;
    value.parse().map_err(|_| Error::InvalidInput)
}

pub fn routes<C: Reconciliation, R: Repair, L: Limits, A: AccountLimits>(
    checks: C,
    repairs: R,
    limits: L,
    accounts: A,
) -> Router {
    Router::new()
        .route(
            "/admin/reconciliation",
            get(reconcile::<C>).with_state(checks.clone()),
        )
        .route(
            "/admin/reconciliation/windows",
            get(windows::<C>).with_state(checks),
        )
        .route(
            "/admin/wallets/{id}/rebuild",
            post(rebuild::<R>).with_state(repairs.clone()),
        )
        .route(
            "/admin/windows/{id}/rebuild",
            post(rebuild_window::<R>).with_state(repairs),
        )
        .route(
            "/admin/limits",
            post(create_limit::<L>).with_state(limits.clone()),
        )
        .route(
            "/admin/accounts/{id}/limits/{limit}/reset",
            post(reset_account_limit::<L>).with_state(limits),
        )
        .route(
            "/admin/accounts/{id}/limits",
            get(account_limits::<A>).with_state(accounts),
        )
}

pub fn archive_route<S: Archive>(archive_store: S) -> Router {
    Router::new().route(
        "/admin/operations/archive",
        post(archive::<S>).with_state(archive_store),
    )
}

pub fn notices_route<S: Notices>(signals: S) -> Router {
    Router::new().route("/notices", get(notices::<S>).with_state(signals))
}
