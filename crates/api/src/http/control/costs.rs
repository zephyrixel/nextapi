use crate::http::{
    Operation,
    error::Error,
    session::Admin,
    write::{authenticated, revision, text, typed_id},
};
use application::{
    resources::{self, Policy, Shadow},
    write::AuthenticatedWrite,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use core_types::{AccountId, Amount, CallId, GroupId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

type Result<T> = std::result::Result<T, Error>;
type Read = Operation<AccountId, Value>;
type Save = Operation<(AuthenticatedWrite, i64, i64, Policy), ()>;
type Report = Operation<GroupId, Vec<Value>>;
type Sample = Operation<(AuthenticatedWrite, i64, Vec<i64>), i64>;
type Reconcile = Operation<(AuthenticatedWrite, i64, CallId, String, Amount), ()>;
type Create = Operation<(AuthenticatedWrite, i64, String, String, Vec<i64>), i64>;

pub fn routes(
    read: Read,
    save: Save,
    report: Report,
    collect: Sample,
    record: Reconcile,
    create: Create,
) -> Router {
    Router::new()
        .route(
            "/admin/accounts/{id}/shadow",
            post(shadow).with_state(create),
        )
        .route(
            "/admin/accounts/{id}/policy",
            get(account_policy)
                .with_state(read)
                .merge(put(save_policy).with_state(save)),
        )
        .route(
            "/admin/accounts/{id}/costs",
            post(reconcile).with_state(record),
        )
        .route(
            "/admin/groups/{id}/costs",
            get(costs)
                .with_state(report.clone())
                .merge(post(sample).with_state((report, collect))),
        )
}
async fn shadow(
    State(create): State<Create>,
    Admin(actor): Admin,
    Path(parent): Path<i64>,
    h: HeaderMap,
    Json(input): Json<Shadow>,
) -> Result<Json<String>> {
    let cmd = authenticated(&actor, &h, None, &(parent, &input))?;
    let groups = input.groups()?;
    Ok(Json(
        create((
            cmd,
            parent,
            text(input.name)?,
            input.quota_dimension,
            groups,
        ))
        .await?
        .to_string(),
    ))
}
async fn account_policy(
    State(read): State<Read>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Value>> {
    Ok(Json(
        read(id.try_into().map_err(|_| Error::NotFound)?).await?,
    ))
}
async fn save_policy(
    State(save): State<Save>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
    h: HeaderMap,
    Json(policy): Json<Policy>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &h, Some(id), &policy)?;
    save((cmd, id, revision(&h)?, policy)).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn costs(
    State(report): State<Report>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Vec<Value>>> {
    let Ok(group) = id.try_into() else {
        return Ok(Json(Vec::new()));
    };
    Ok(Json(report(group).await?))
}
async fn sample(
    State((report, collect)): State<(Report, Sample)>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    h: HeaderMap,
    Json(accounts): Json<Vec<String>>,
) -> Result<Json<Vec<Value>>> {
    let cmd = authenticated(&actor, &h, Some(group), &accounts)?;
    collect((cmd, group, resources::sample_accounts(&accounts)?)).await?;
    Ok(Json(report(group.try_into()?).await?))
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    call_id: String,
    invoice_line: String,
    paid: String,
}
async fn reconcile(
    State(record): State<Reconcile>,
    Admin(actor): Admin,
    Path(account): Path<i64>,
    h: HeaderMap,
    Json(receipt): Json<Receipt>,
) -> Result<StatusCode> {
    let paid = resources::receipt(&receipt.invoice_line, &receipt.paid)?;
    let cmd = authenticated(&actor, &h, Some(account), &receipt)?;
    record((
        cmd,
        account,
        typed_id(&receipt.call_id)?,
        receipt.invoice_line,
        paid,
    ))
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
