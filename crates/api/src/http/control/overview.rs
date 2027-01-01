use application::overview::{ProviderActivity, Reports, UsageBucket, UserSummary};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::Utc;
use core_types::UserId;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::http::{
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{Admin, User},
    write::{id, text},
};

type Result<T> = std::result::Result<T, Error>;

pub fn routes<R: Reports>(reports: R) -> Router {
    Router::new()
        .route(
            "/me/overview",
            get(workspace::<R>).with_state(reports.clone()),
        )
        .route(
            "/admin/overview",
            get(operations::<R>).with_state(reports.clone()),
        )
        .route(
            "/admin/accounts/activity",
            get(activity::<R>).with_state(reports.clone()),
        )
        .route("/admin/users", get(users::<R>).with_state(reports))
}

#[derive(Serialize, ToSchema)]
pub struct Bucket {
    day: Option<String>,
    model: Option<String>,
    calls: i64,
    settled: i64,
    released: i64,
    reviews: i64,
    tokens: String,
    charge_usd: String,
}

impl From<UsageBucket> for Bucket {
    fn from(b: UsageBucket) -> Self {
        Self {
            day: b.day,
            model: b.model,
            calls: b.calls,
            settled: b.settled,
            released: b.released,
            reviews: b.reviews,
            tokens: b.tokens,
            charge_usd: b.charge,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct Membership {
    id: String,
    name: String,
    platform: String,
    rpm: i32,
    default_rpm: i32,
    price_factor: String,
}

#[derive(Serialize, ToSchema)]
pub struct Workspace {
    as_of: String,
    groups: Vec<Membership>,
    platform_quotas: Vec<serde_json::Value>,
    /// UTC today and six preceding days. Null day and model denotes the total.
    usage: Vec<Bucket>,
}

#[derive(Serialize, ToSchema)]
pub struct AccountActivity {
    id: String,
    name: String,
    active: i64,
    capacity: i32,
    attempts: i64,
    rejected: i64,
    unknown: i64,
    tokens: String,
    cost_usd: String,
    p95_ms: Option<i64>,
    health: Option<String>,
    checked_at: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Cashflow {
    currency: String,
    paid: i64,
    received_minor: String,
    refunded_minor: String,
}

#[derive(Serialize, ToSchema)]
pub struct Operations {
    as_of: String,
    usage: Vec<Bucket>,
    /// Today's activity for up to 100 accounts, ordered by occupancy and attempts.
    accounts: Vec<AccountActivity>,
    /// Today's actual receipts and settled refunds per tender currency.
    cashflow: Vec<Cashflow>,
}

#[derive(Serialize, ToSchema)]
pub struct UserRow {
    id: String,
    display_name: String,
    enabled: bool,
    revision: String,
    groups: Vec<String>,
    capacity: i32,
    rpm: i32,
}

impl From<UserSummary> for UserRow {
    fn from(u: UserSummary) -> Self {
        Self {
            id: u.id.to_string(),
            display_name: u.display_name,
            revision: u.revision.to_string(),
            enabled: u.enabled,
            groups: u.groups.into_iter().map(|id| id.to_string()).collect(),
            capacity: u.capacity,
            rpm: u.rpm,
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in=Query)]
pub struct SearchUsers {
    group_id: Option<String>,
    before: Option<String>,
    name: Option<String>,
}

#[utoipa::path(get,path="/api/v2/me/overview",operation_id="getWorkspace",
    responses((status=200,body=Workspace),(status="default",body=ErrorEnvelope)))]
pub async fn workspace<R: Reports>(
    State(overview): State<R>,
    User(actor): User,
) -> Result<Json<Workspace>> {
    Ok(Json(
        workspace_view(
            &overview,
            actor.id.try_into().map_err(|_| Error::InvalidInput)?,
        )
        .await?,
    ))
}

pub async fn workspace_view(overview: &impl Reports, user: UserId) -> Result<Workspace> {
    let at = Utc::now();
    let application::overview::Workspace {
        groups,
        platform_quotas,
        usage,
    } = overview.workspace(user, at).await?;
    Ok(Workspace {
        platform_quotas,
        as_of: at.to_rfc3339(),
        groups: groups
            .into_iter()
            .map(|g| Membership {
                id: g.id.to_string(),
                name: g.name,
                platform: g.platform,
                rpm: g.rpm,
                default_rpm: g.default_rpm,
                price_factor: g.price_factor,
            })
            .collect(),
        usage: usage.into_iter().map(Into::into).collect(),
    })
}

#[utoipa::path(get,path="/api/v2/admin/overview",operation_id="getOperations",
    responses((status=200,body=Operations),(status="default",body=ErrorEnvelope)))]
pub async fn operations<R: Reports>(
    State(overview): State<R>,
    Admin(_): Admin,
) -> Result<Json<Operations>> {
    Ok(Json(operations_view(&overview).await?))
}

pub async fn operations_view(overview: &impl Reports) -> Result<Operations> {
    let at = Utc::now();
    let application::overview::Operations {
        usage,
        accounts,
        cashflow,
    } = overview.operations(at).await?;
    Ok(Operations {
        as_of: at.to_rfc3339(),
        usage: usage.into_iter().map(Into::into).collect(),
        accounts: accounts.into_iter().map(AccountActivity::from).collect(),
        cashflow: cashflow
            .into_iter()
            .map(|c| Cashflow {
                currency: c.currency,
                paid: c.paid,
                received_minor: c.received,
                refunded_minor: c.refunded,
            })
            .collect(),
    })
}

#[utoipa::path(get,path="/api/v2/admin/users",operation_id="searchUsers",params(SearchUsers),
    responses((status=200,body=Page<UserRow>),(status="default",body=ErrorEnvelope)))]
pub async fn users<R: Reports>(
    State(overview): State<R>,
    Admin(_): Admin,
    Query(query): Query<SearchUsers>,
) -> Result<Json<Page<UserRow>>> {
    Ok(Json(user_page(&overview, query).await?))
}

pub async fn user_page(overview: &impl Reports, query: SearchUsers) -> Result<Page<UserRow>> {
    let rows = overview
        .users(
            query.group_id.as_deref().map(id).transpose()?,
            query.before.as_deref().map(id).transpose()?,
            query.name.map(text).transpose()?.as_deref(),
        )
        .await?;
    let (rows, next_cursor) = application::overview::user_page(rows, |row| row.id);
    Ok(Page {
        next_cursor: next_cursor.map(|id| id.to_string()),
        as_of: Utc::now().to_rfc3339(),
        items: rows.into_iter().map(UserRow::from).collect(),
    })
}

impl From<ProviderActivity> for AccountActivity {
    fn from(a: ProviderActivity) -> Self {
        Self {
            id: a.id.to_string(),
            name: a.name,
            active: a.active,
            capacity: a.capacity,
            attempts: a.attempts,
            rejected: a.rejected,
            unknown: a.unknown,
            p95_ms: a.p95_ms,
            health: a.health,
            checked_at: a.checked_at.map(|t| t.to_rfc3339()),
            tokens: a.units,
            cost_usd: a.cost,
        }
    }
}

#[derive(Deserialize)]
pub struct Accounts {
    ids: String,
}

#[utoipa::path(get,path="/api/v2/admin/accounts/activity",operation_id="accountActivity",
    params(("ids"=String,Query)),responses((status=200,body=Vec<AccountActivity>),(status="default",body=ErrorEnvelope)))]
pub async fn activity<R: Reports>(
    State(overview): State<R>,
    Admin(_): Admin,
    Query(q): Query<Accounts>,
) -> Result<Json<Vec<AccountActivity>>> {
    let accounts = q.ids.split(',').map(id).collect::<Result<Vec<_>>>()?;
    if accounts.len() > 100 {
        return Err(Error::InvalidInput);
    }
    let rows = overview.activity(Utc::now(), &accounts).await?;
    Ok(Json(rows.into_iter().map(Into::into).collect()))
}
