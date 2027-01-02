use crate::http::{
    error::Error,
    page::{Page, timestamp, watermark},
    write::{id, text},
};
use application::overview::{ProviderActivity, Reports, UsageBucket, UserSummary};
use core_types::UserId;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
type Result<T> = std::result::Result<T, Error>;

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

pub async fn workspace_view(overview: &impl Reports, user: UserId) -> Result<Workspace> {
    let at = watermark();
    let application::overview::Workspace {
        groups,
        platform_quotas,
        usage,
    } = overview.workspace(user, at).await?;
    Ok(Workspace {
        platform_quotas,
        as_of: timestamp(at),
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

pub async fn operations_view(overview: &impl Reports) -> Result<Operations> {
    let at = watermark();
    let application::overview::Operations {
        usage,
        accounts,
        cashflow,
    } = overview.operations(at).await?;
    Ok(Operations {
        as_of: timestamp(at),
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

pub async fn user_page(overview: &impl Reports, query: SearchUsers) -> Result<Page<UserRow>> {
    let rows = overview
        .users(
            query.group_id.as_deref().map(id).transpose()?,
            query.before.as_deref().map(id).transpose()?,
            query.name.map(text).transpose()?.as_deref(),
        )
        .await?;
    Ok(Page::with_cursor(
        rows.into_iter().map(UserRow::from),
        application::overview::USER_PAGE_LENGTH,
        |row| row.id.clone(),
    ))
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
