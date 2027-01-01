use super::*;
use application::overview::{
    Member, OperationsReport, PaymentTotals, ProviderActivity, UsageBucket, UserSummary,
    WorkspaceReport,
};
use application::overview::{Operations, USER_PAGE_LENGTH, UsageScope, Workspace};
use application::write::Failure;
use core_types::UserId;
use gateway::usage::ManagementCall;
use sqlx::Row;

#[derive(Clone)]
pub struct PgOverview {
    pub(super) ordinary: PgPool,
}

impl PgOverview {
    /// Individual reads use separate connections and retain their original observation times.
    pub async fn workspace(&self, user: UserId, at: Time) -> Result<WorkspaceReport> {
        let (groups, platform_quotas, usage) = tokio::try_join!(
            self.user_groups(user.get()),
            self.platform_quotas(user),
            self.usage_buckets(UsageScope::Member(user), at),
        )?;
        Ok(Workspace {
            groups,
            platform_quotas,
            usage,
        })
    }

    pub async fn operations(&self, at: Time) -> Result<OperationsReport> {
        let (usage, accounts, cashflow) = tokio::try_join!(
            self.usage_buckets(UsageScope::Operations, at),
            self.activity(at, &[]),
            self.payment_totals(at),
        )?;
        Ok(Operations {
            usage,
            accounts,
            cashflow,
        })
    }

    async fn usage_buckets(&self, scope: UsageScope, at: Time) -> Result<Vec<UsageBucket>> {
        Ok(sqlx::query(
            "WITH source AS (
            SELECT (created_at AT TIME ZONE 'UTC')::date AS day, model,state,amount,settled_tokens
            FROM report_calls WHERE ($1::bigint IS NULL OR user_id=$1) AND created_at<=$2
                AND created_at>=date_trunc('day',$2::timestamptz,'UTC')-interval '144 hours'
        ) SELECT day::text,model,count(*) AS calls,
            count(*) FILTER (WHERE state='settled') settled,
            count(*) FILTER (WHERE state='released') released,
            count(*) FILTER (WHERE state='review') reviews,
            coalesce(sum(settled_tokens),0)::text tokens,
            coalesce(sum(amount),0)::text charge
          FROM source GROUP BY GROUPING SETS ((day),(model),())
          ORDER BY day DESC NULLS LAST,model IS NULL DESC,calls DESC,model LIMIT 58",
        )
        .bind(scope.member().map(UserId::get))
        .bind(at)
        .try_map(|row: sqlx::postgres::PgRow| {
            Ok(UsageBucket {
                day: row.try_get("day")?,
                model: row.try_get("model")?,
                calls: row.try_get("calls")?,
                settled: row.try_get("settled")?,
                released: row.try_get("released")?,
                reviews: row.try_get("reviews")?,
                tokens: row.try_get("tokens")?,
                charge: row.try_get("charge")?,
            })
        })
        .fetch_all(&self.ordinary)
        .await?)
    }

    async fn user_groups(&self, user: i64) -> Result<Vec<Member>> {
        Ok(sqlx::query(
            "SELECT g.id,g.name,c.platform,coalesce(m.rpm_override,m.rpm) rpm,coalesce(m.price_factor,1)::text price_factor,m.rpm default_rpm
            FROM memberships m JOIN groups g ON g.id=m.group_id JOIN channels c ON c.group_id=g.id
            WHERE m.user_id=$1 ORDER BY g.id",
        )
        .bind(user)
        .try_map(|row: sqlx::postgres::PgRow| {
            Ok(Member {
                id: row.try_get("id")?,
                name: row.try_get("name")?,
                platform: row.try_get("platform")?,
                rpm: row.try_get("rpm")?,
                default_rpm: row.try_get("default_rpm")?,
                price_factor: row.try_get("price_factor")?,
            })
        })
        .fetch_all(&self.ordinary)
        .await?)
    }

    /// Aggregate attempts once per account, independently of how many
    /// groups expose it. Percentiles use only completed upstream attempts.
    pub async fn activity(&self, at: Time, accounts: &[i64]) -> Result<Vec<ProviderActivity>> {
        Ok(sqlx::query("WITH stats AS (
            SELECT a.account_id,count(*) attempts,sum(a.cost) cost,
                count(*) FILTER (WHERE a.acceptance='rejected') rejected,
                count(*) FILTER (WHERE a.acceptance='unknown') unknown,
                percentile_disc(0.95) WITHIN GROUP
                  (ORDER BY (extract(epoch FROM (a.finished_at-a.started_at))*1000)::bigint) p95_ms,
                sum(c.settled_tokens) FILTER (WHERE a.ordinal=c.generation) units
            FROM attempts a JOIN report_calls c ON c.id=a.call_id
            WHERE a.started_at>=date_trunc('day',$1::timestamptz,'UTC') AND a.started_at<=$1
                AND (cardinality($2::bigint[])=0 OR a.account_id=ANY($2)) GROUP BY a.account_id
        ), busy AS (
            SELECT resource_id,count(*) active FROM slot WHERE kind='account'
                AND (hold_until_confirmed OR expires_at>$1) GROUP BY resource_id
        ) SELECT a.id,a.name,coalesce(b.active,0) active,c.ceiling capacity,
            coalesce(s.attempts,0) attempts,coalesce(s.rejected,0) rejected,coalesce(s.unknown,0) unknown,s.p95_ms,
            CASE WHEN NOT a.enabled THEN 'disabled' WHEN h.next_check>$1 AND h.expires_at>$1
                AND h.leased_until IS NULL THEN h.health END health,h.checked_at,
            coalesce(s.units,0)::text units,coalesce(s.cost,0)::text cost
            FROM accounts a JOIN capacity c ON c.resource_id=coalesce(a.parent_id,a.id) AND c.kind='account'
            LEFT JOIN stats s ON s.account_id=a.id LEFT JOIN busy b ON b.resource_id=coalesce(a.parent_id,a.id)
            LEFT JOIN account_authorizations h ON h.account_id=coalesce(a.parent_id,a.id)
            WHERE cardinality($2)=0 OR a.id=ANY($2)
            ORDER BY active DESC,attempts DESC,a.id LIMIT 100")
        .bind(at).bind(accounts)
        .try_map(|row: sqlx::postgres::PgRow| {
            Ok(ProviderActivity {
                id: row.try_get("id")?,
                name: row.try_get("name")?,
                active: row.try_get("active")?,
                capacity: row.try_get("capacity")?,
                attempts: row.try_get("attempts")?,
                rejected: row.try_get("rejected")?,
                unknown: row.try_get("unknown")?,
                p95_ms: row.try_get("p95_ms")?,
                health: row.try_get("health")?,
                checked_at: row.try_get("checked_at")?,
                units: row.try_get("units")?,
                cost: row.try_get("cost")?,
            })
        }).fetch_all(&self.ordinary).await?)
    }

    /// Attribute receipts and refund settlements to their own UTC days.
    pub async fn payment_totals(&self, at: Time) -> Result<Vec<PaymentTotals>> {
        Ok(sqlx::query(
            "SELECT currency::text,
                count(*) FILTER (WHERE kind='receipt') paid,
                coalesce(sum(minor) FILTER (WHERE kind='receipt'),0)::text received,
                coalesce(sum(minor) FILTER (WHERE kind='refund'),0)::numeric(38,0)::text refunded
             FROM cashflow_events
             WHERE recognized_at BETWEEN date_trunc('day',$1::timestamptz,'UTC') AND $1
             GROUP BY currency ORDER BY currency",
        )
        .bind(at)
        .try_map(|row: sqlx::postgres::PgRow| {
            Ok(PaymentTotals {
                currency: row.try_get("currency")?,
                paid: row.try_get("paid")?,
                received: row.try_get("received")?,
                refunded: row.try_get("refunded")?,
            })
        })
        .fetch_all(&self.ordinary)
        .await?)
    }

    async fn member_details(&self, user: UserId) -> Result<UserSummary> {
        Ok(sqlx::query("SELECT u.id,coalesce(u.display_name,u.name) display_name,u.enabled,u.revision,
            ARRAY(SELECT m.group_id FROM memberships m WHERE m.user_id=u.id ORDER BY m.group_id) AS groups,
            c.ceiling capacity,c.rpm
            FROM users u JOIN capacity c ON c.kind='user' AND c.resource_id=u.id
            WHERE u.id=$1 AND u.deleted_at IS NULL")
        .bind(user.get())
        .try_map(user_summary).fetch_one(&self.ordinary).await?)
    }

    pub async fn users(
        &self,
        group: Option<i64>,
        before: Option<i64>,
        name: Option<&str>,
    ) -> Result<Vec<UserSummary>> {
        Ok(sqlx::query("SELECT u.id,coalesce(u.display_name,u.name) display_name,u.enabled,u.revision,
            ARRAY(SELECT m.group_id FROM memberships m WHERE m.user_id=u.id ORDER BY m.group_id) AS groups,
            c.ceiling capacity,c.rpm
            FROM users u JOIN capacity c ON c.kind='user' AND c.resource_id=u.id
            WHERE u.deleted_at IS NULL AND ($1::bigint IS NULL OR EXISTS(SELECT FROM memberships m WHERE m.user_id=u.id AND m.group_id=$1))
              AND ($2::bigint IS NULL OR u.id<$2)
              AND ($3::text IS NULL OR strpos(lower(coalesce(u.display_name,u.name)),lower($3))>0)
            ORDER BY u.id DESC LIMIT $4")
        .bind(group).bind(before).bind(name).bind((USER_PAGE_LENGTH+1) as i64)
        .try_map(user_summary).fetch_all(&self.ordinary).await?)
    }
}

impl PgOverview {
    async fn platform_quotas(&self, user: UserId) -> Result<Vec<serde_json::Value>> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('platform',p.name,'period',l.dimension,
        'ceiling',l.ceiling::text,'used',coalesce(w.used,0)::text,'held',coalesce(w.held,0)::text,'ends_at',w.ends_at)
        FROM platforms p JOIN hard_limits l ON l.scope_kind='platform' AND l.scope_id=p.id
        LEFT JOIN quota_windows w ON w.generation=l.id AND w.scope_kind=l.scope_kind AND w.scope_id=p.id
           AND w.starts_at<=now() AND now()<w.ends_at
        WHERE EXISTS(SELECT FROM memberships m JOIN channels c USING(group_id) WHERE m.user_id=$1 AND c.platform=p.name)
        ORDER BY p.name,l.dimension").bind(user.get()).fetch_all(&self.ordinary).await?)
    }
}

impl PgOverview {
    async fn management_usage(
        &self,
        user: Option<UserId>,
        before: Option<core_types::CallId>,
    ) -> Result<Vec<ManagementCall>> {
        let rows = sqlx::query_as(
            "SELECT id,user_id,model,state,amount::text,dimension,units,created_at
            FROM report_calls WHERE ($1::bigint IS NULL OR user_id=$1) AND ($2::bigint IS NULL OR id<$2)
            ORDER BY id DESC LIMIT 50",
        )
        .bind(user.map(UserId::get))
        .bind(before.map(core_types::CallId::get))
        .fetch_all(&self.ordinary)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(id, user_id, model, state, amount, dimension, units, created_at)| {
                    ManagementCall {
                        id,
                        user_id,
                        model,
                        state,
                        amount,
                        dimension,
                        units,
                        created_at,
                    }
                },
            )
            .collect())
    }
}

impl application::overview::Reports for PgOverview {
    async fn workspace(
        &self,
        user: UserId,
        at: Time,
    ) -> std::result::Result<WorkspaceReport, Failure> {
        Ok(PgOverview::workspace(self, user, at).await?)
    }

    async fn operations(&self, at: Time) -> std::result::Result<OperationsReport, Failure> {
        Ok(PgOverview::operations(self, at).await?)
    }

    async fn users(
        &self,
        group: Option<i64>,
        before: Option<i64>,
        name: Option<&str>,
    ) -> std::result::Result<Vec<UserSummary>, Failure> {
        Ok(PgOverview::users(self, group, before, name).await?)
    }

    async fn activity(
        &self,
        at: Time,
        accounts: &[i64],
    ) -> std::result::Result<Vec<ProviderActivity>, Failure> {
        Ok(PgOverview::activity(self, at, accounts).await?)
    }
}

fn user_summary(row: sqlx::postgres::PgRow) -> std::result::Result<UserSummary, sqlx::Error> {
    Ok(UserSummary {
        id: row.try_get("id")?,
        display_name: row.try_get("display_name")?,
        enabled: row.try_get("enabled")?,
        revision: row.try_get("revision")?,
        groups: row.try_get("groups")?,
        capacity: row.try_get("capacity")?,
        rpm: row.try_get("rpm")?,
    })
}

impl application::overview::MemberReports for PgOverview {
    async fn user_groups(&self, user: i64) -> std::result::Result<Vec<Member>, Failure> {
        Ok(PgOverview::user_groups(self, user).await?)
    }

    async fn platform_quotas(
        &self,
        user: UserId,
    ) -> std::result::Result<Vec<serde_json::Value>, Failure> {
        Ok(PgOverview::platform_quotas(self, user).await?)
    }

    async fn member_details(&self, user: UserId) -> std::result::Result<UserSummary, Failure> {
        Ok(PgOverview::member_details(self, user).await?)
    }
}

impl application::overview::UsageReports for PgOverview {
    async fn usage_buckets(
        &self,
        scope: UsageScope,
        at: Time,
    ) -> std::result::Result<Vec<UsageBucket>, Failure> {
        Ok(PgOverview::usage_buckets(self, scope, at).await?)
    }

    async fn management_usage(
        &self,
        user: Option<UserId>,
        before: Option<core_types::CallId>,
    ) -> std::result::Result<Vec<ManagementCall>, Failure> {
        Ok(PgOverview::management_usage(self, user, before).await?)
    }
}
