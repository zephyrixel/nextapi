use super::state::{MemberAdmin, Overview};
use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope, Page},
};
use chrono::Utc;
use core_types::UserId;
use serde::{Deserialize, Serialize};
use storage::PgOverview;
use storage::pg::overview::UsageBucket;
use utoipa::{IntoParams, ToSchema};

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

#[derive(Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in=Query)]
pub struct SearchUsers {
    group_id: Option<String>,
    before: Option<String>,
    name: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UserStatus {
    enabled: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum RateChange {
    Set { rpm: i32 },
    Clear,
}

#[utoipa::path(get,path="/api/v2/me/overview",operation_id="getWorkspace",
    responses((status=200,body=Workspace),(status="default",body=ErrorEnvelope)))]
pub async fn workspace(
    State(Overview(overview)): State<Overview>,
    User(actor): User,
) -> Result<Json<Workspace>> {
    Ok(Json(workspace_view(&overview, actor.id.try_into()?).await?))
}

pub(crate) async fn workspace_view(overview: &PgOverview, user: UserId) -> Result<Workspace> {
    let at = Utc::now();
    let (groups, platform_quotas, usage) = tokio::try_join!(
        overview.user_groups(user.get()),
        overview.platform_quotas(user),
        overview.usage_buckets(Some(user.get()), at)
    )?;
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
pub async fn operations(
    State(Overview(overview)): State<Overview>,
    Admin(_): Admin,
) -> Result<Json<Operations>> {
    Ok(Json(operations_view(&overview).await?))
}

pub(crate) async fn operations_view(overview: &PgOverview) -> Result<Operations> {
    let at = Utc::now();
    let (usage, accounts, cashflow) = tokio::try_join!(
        overview.usage_buckets(None, at),
        overview.activity(at, &[]),
        overview.payment_totals(at)
    )?;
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
pub async fn users(
    State(Overview(overview)): State<Overview>,
    Admin(_): Admin,
    Query(query): Query<SearchUsers>,
) -> Result<Json<Page<UserRow>>> {
    Ok(Json(user_page(&overview, query).await?))
}

pub(crate) async fn user_page(overview: &PgOverview, query: SearchUsers) -> Result<Page<UserRow>> {
    let mut rows = overview
        .users(
            query.group_id.as_deref().map(id).transpose()?,
            query.before.as_deref().map(id).transpose()?,
            query.name.map(text).transpose()?.as_deref(),
        )
        .await?;
    let next_cursor = if rows.len() > 50 {
        rows.pop();
        rows.last().map(|r| r.id.to_string())
    } else {
        None
    };
    Ok(Page {
        next_cursor,
        as_of: Utc::now().to_rfc3339(),
        items: rows
            .into_iter()
            .map(|u| UserRow {
                id: u.id.to_string(),
                display_name: u.display_name,
                revision: u.revision.to_string(),
                enabled: u.enabled,
                groups: u.groups.into_iter().map(|id| id.to_string()).collect(),
                capacity: u.capacity,
                rpm: u.rpm,
            })
            .collect(),
    })
}

#[utoipa::path(put,path="/api/v2/admin/users/{id}/status",operation_id="setUserStatus",request_body=UserStatus,
    params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set_status(
    State(MemberAdmin(members)): State<MemberAdmin>,
    Admin(actor): Admin,
    Path(user): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<UserStatus>,
) -> Result<StatusCode> {
    set_member_status(
        &members,
        WriteRequest::console(&actor, &headers),
        user,
        body,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn set_member_status(
    members: &storage::PgMemberAdmin,
    write: WriteRequest<'_>,
    user: i64,
    body: UserStatus,
) -> Result<()> {
    let expected = write.revision()?;
    let cmd = write.command("user_status", Some(user), &body)?;
    members.set_enabled(cmd, expected, body.enabled).await?;
    Ok(())
}

#[utoipa::path(put,path="/api/v2/admin/users/{id}/groups/{group}/rpm",operation_id="setGroupRpm",request_body=RateChange,
    params(("id"=String,Path),("group"=String,Path),("Idempotency-Key"=String,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set_rpm(
    State(MemberAdmin(members)): State<MemberAdmin>,
    Admin(actor): Admin,
    Path((user, group)): Path<(i64, i64)>,
    headers: HeaderMap,
    Json(body): Json<RateChange>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &headers, "group_rpm", Some(user), &(group, &body))?;
    let rpm = match body {
        RateChange::Set { rpm } if (0..=1_000_000).contains(&rpm) => Some(rpm),
        RateChange::Clear => None,
        _ => return Err(ErrorCode::InvalidInput),
    };
    members
        .change_rpm(cmd, group.try_into().map_err(|_| ErrorCode::NotFound)?, rpm)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

impl From<storage::pg::overview::ProviderActivity> for AccountActivity {
    fn from(a: storage::pg::overview::ProviderActivity) -> Self {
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
pub async fn activity(
    State(Overview(overview)): State<Overview>,
    Admin(_): Admin,
    Query(q): Query<Accounts>,
) -> Result<Json<Vec<AccountActivity>>> {
    let accounts = q.ids.split(',').map(id).collect::<Result<Vec<_>>>()?;
    if accounts.len() > 100 {
        return Err(ErrorCode::InvalidInput);
    }
    let rows = overview.activity(Utc::now(), &accounts).await?;
    Ok(Json(rows.into_iter().map(Into::into).collect()))
}
