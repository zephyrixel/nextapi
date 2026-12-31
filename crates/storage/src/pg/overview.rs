use super::*;

#[derive(sqlx::FromRow)]
pub struct UsageBucket {
    pub day: Option<String>,
    pub model: Option<String>,
    pub calls: i64,
    pub settled: i64,
    pub released: i64,
    pub reviews: i64,
    pub tokens: String,
    pub charge: String,
}

#[derive(sqlx::FromRow)]
pub struct Member {
    pub id: i64,
    pub name: String,
    pub platform: String,
    pub rpm: i32,
    pub default_rpm: i32,
    pub price_factor: String,
}

#[derive(sqlx::FromRow)]
pub struct ProviderActivity {
    pub id: i64,
    pub name: String,
    pub active: i64,
    pub capacity: i32,
    pub attempts: i64,
    pub rejected: i64,
    pub unknown: i64,
    pub p95_ms: Option<i64>,
    pub health: Option<String>,
    pub checked_at: Option<Time>,
    pub units: String,
    pub cost: String,
}

#[derive(sqlx::FromRow)]
pub struct PaymentTotals {
    pub currency: String,
    pub paid: i64,
    pub received: String,
    pub refunded: String,
}

#[derive(sqlx::FromRow)]
pub struct UserSummary {
    pub id: i64,
    pub display_name: String,
    pub enabled: bool,
    pub revision: i64,
    pub groups: Vec<i64>,
    pub capacity: i32,
    pub rpm: i32,
}

impl PgStore {
    pub async fn usage_buckets(&self, user: Option<i64>, at: Time) -> Result<Vec<UsageBucket>> {
        Ok(sqlx::query_as("WITH source AS (
            SELECT (created_at AT TIME ZONE 'UTC')::date AS day, model,state,units,amount,dimension
            FROM calls WHERE ($1::bigint IS NULL OR user_id=$1) AND created_at<=$2
                AND created_at>=date_trunc('day',$2::timestamptz,'UTC')-interval '144 hours'
        ) SELECT day::text,model,count(*) AS calls,
            count(*) FILTER (WHERE state='settled') settled,
            count(*) FILTER (WHERE state='released') released,
            count(*) FILTER (WHERE state='review') reviews,
            coalesce(sum(units) FILTER (WHERE dimension='total_tokens' AND state='settled'),0)::text tokens,
            coalesce(sum(amount),0)::text charge
          FROM source GROUP BY GROUPING SETS ((day),(model),())
          ORDER BY day DESC NULLS LAST,model IS NULL DESC,calls DESC,model LIMIT 58")
            .bind(user).bind(at).fetch_all(&self.ordinary).await?)
    }

    pub async fn user_groups(&self, user: i64) -> Result<Vec<Member>> {
        Ok(sqlx::query_as(
            "SELECT g.id,g.name,c.platform,coalesce(m.rpm_override,m.rpm) rpm,coalesce(m.price_factor,1)::text price_factor,m.rpm default_rpm
            FROM memberships m JOIN groups g ON g.id=m.group_id JOIN channels c ON c.group_id=g.id
            WHERE m.user_id=$1 ORDER BY g.id",
        )
        .bind(user)
        .fetch_all(&self.ordinary)
        .await?)
    }

    /// Aggregate attempts once per account, independently of how many
    /// groups expose it. Percentiles use only completed upstream attempts.
    pub async fn activity(&self, at: Time, accounts: &[i64]) -> Result<Vec<ProviderActivity>> {
        Ok(sqlx::query_as("WITH stats AS (
            SELECT a.account_id,count(*) attempts,sum(a.cost) cost,
                count(*) FILTER (WHERE a.acceptance='rejected') rejected,
                count(*) FILTER (WHERE a.acceptance='unknown') unknown,
                percentile_disc(0.95) WITHIN GROUP
                  (ORDER BY (extract(epoch FROM (a.finished_at-a.started_at))*1000)::bigint) p95_ms,
                sum(c.units) FILTER (WHERE c.state='settled' AND c.dimension='total_tokens'
                  AND a.ordinal=c.generation) units
            FROM attempts a JOIN calls c ON c.id=a.call_id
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
            .bind(at).bind(accounts).fetch_all(&self.ordinary).await?)
    }

    /// Attribute receipts and refund settlements to their own UTC days.
    pub async fn payment_totals(&self, at: Time) -> Result<Vec<PaymentTotals>> {
        Ok(sqlx::query_as("WITH t AS (SELECT date_trunc('day',$1::timestamptz,'UTC') start), events AS (
            SELECT e.currency,1 n,e.minor::numeric received,0 refunded
            FROM t,orders o JOIN external_checkouts e ON e.order_id=o.id
            WHERE o.paid_at BETWEEN t.start AND $1
            UNION ALL
            SELECT e.currency,0,0,r.minor_units::numeric*e.minor/o.minor_units
            FROM t,refunds r JOIN orders o ON o.id=r.order_id JOIN external_checkouts e ON e.order_id=o.id
            WHERE r.approved_at BETWEEN t.start AND $1 AND r.settlement_id IS NOT NULL
        ) SELECT currency::text,sum(n) paid,sum(received)::text received,sum(refunded)::numeric(38,0)::text refunded
          FROM events GROUP BY currency ORDER BY currency").bind(at).fetch_all(&self.ordinary).await?)
    }

    pub async fn users(
        &self,
        group: Option<i64>,
        before: Option<i64>,
        name: Option<&str>,
    ) -> Result<Vec<UserSummary>> {
        Ok(sqlx::query_as("SELECT u.id,coalesce(u.display_name,u.name) display_name,u.enabled,u.revision,
            ARRAY(SELECT m.group_id FROM memberships m WHERE m.user_id=u.id ORDER BY m.group_id) AS groups,
            c.ceiling capacity,c.rpm
            FROM users u JOIN capacity c ON c.kind='user' AND c.resource_id=u.id
            WHERE u.deleted_at IS NULL AND ($1::bigint IS NULL OR EXISTS(SELECT FROM memberships m WHERE m.user_id=u.id AND m.group_id=$1))
              AND ($2::bigint IS NULL OR u.id<$2)
              AND ($3::text IS NULL OR strpos(lower(coalesce(u.display_name,u.name)),lower($3))>0)
            ORDER BY u.id DESC LIMIT 51").bind(group).bind(before).bind(name).fetch_all(&self.ordinary).await?)
    }

    pub async fn change_rpm(
        &self,
        cmd: Command,
        admin_revision: i64,
        group: i64,
        rpm: Option<i32>,
    ) -> Result<()> {
        let mut w = self.begin_admin(cmd, admin_revision).await?;
        if w.fresh {
            sqlx::query("UPDATE memberships SET rpm_override=$3 WHERE user_id=$1 AND group_id=$2 RETURNING id")
                .bind(w.id).bind(group).bind(rpm).fetch_one(&mut *w.tx).await?;
        }
        w.commit().await?;
        Ok(())
    }

    pub async fn set_enabled(
        &self,
        cmd: Command,
        admin_revision: i64,
        revision: i64,
        enabled: bool,
    ) -> Result<()> {
        let mut w = self.begin_admin(cmd, admin_revision).await?;
        if w.fresh {
            sqlx::query("UPDATE users SET enabled=$3,revision=revision+1,password_generation=password_generation+1
                WHERE id=$1 AND revision=$2 AND NOT admin AND deleted_at IS NULL AND enabled<>$3 RETURNING id")
                .bind(w.id).bind(revision).bind(enabled).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
            if !enabled {
                sqlx::query("DELETE FROM sessions WHERE user_id=$1")
                    .bind(w.id)
                    .execute(&mut *w.tx)
                    .await?;
                sqlx::query("UPDATE grants SET active=false,revision=revision+1 WHERE user_id=$1 AND active")
                    .bind(w.id).execute(&mut *w.tx).await?;
            }
        }
        w.commit().await?;
        Ok(())
    }
}
