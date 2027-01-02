//! Locking and counting must be two statements under READ COMMITTED.
//! Resource ids use the global sequence. The key order is (kind, id).
use super::*;
use chrono::Duration as Delta;
use gateway::chat::Lease;

pub(super) const TTL: Delta = Delta::seconds(30);

pub(super) async fn lock(tx: &mut Tx<'_>, user: i64, accounts: &[i64], renew: bool) -> Result<()> {
    let sql = if renew {
        "SELECT 1 FROM capacity WHERE (kind='user' AND resource_id=$1) OR (kind='account' AND resource_id IN (SELECT capacity_owner(v) FROM unnest($2::bigint[]) v)) ORDER BY kind,resource_id FOR SHARE"
    } else {
        "SELECT 1 FROM capacity WHERE (kind='user' AND resource_id=$1) OR (kind='account' AND resource_id IN (SELECT capacity_owner(v) FROM unnest($2::bigint[]) v)) ORDER BY kind,resource_id FOR NO KEY UPDATE"
    };
    let rows = sqlx::query(sql)
        .bind(user)
        .bind(accounts)
        .fetch_all(&mut **tx)
        .await?;
    if rows.len() < 1 + usize::from(!accounts.is_empty()) {
        return Err(Error::Denied);
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
pub(super) struct Occupancy {
    pub resource_id: i64,
    rate_ok: bool,
    pub free: bool,
    pub checked: Time,
    pub wake: Option<Time>,
}
impl Occupancy {
    pub fn retry_ms(&self) -> u64 {
        (self.wake.unwrap_or(self.checked + TTL) - self.checked)
            .num_milliseconds()
            .max(1) as u64
    }
}

/// Charge only enabled buckets for a claim that can proceed. A switch
/// keeps the user claim and pays only the new account's RPM. Returning Rate
/// rolls back every other bucket updated in the same statement.
pub(super) async fn snapshot(
    tx: &mut Tx<'_>,
    user: i64,
    account: i64,
    membership: i64,
    group_rpm: i32,
    admission: pool::capacity::Admission,
) -> Result<Occupancy> {
    // RPM and the returned blocker use the same required resources. User
    // capacity wins a tie. Missing roots invalidate the whole snapshot.
    let row: Occupancy = sqlx::query_as("WITH t AS MATERIALIZED (SELECT clock_timestamp() checked),
      occupancy AS MATERIALIZED (
        SELECT c.kind,c.resource_id,c.rpm,c.ceiling>count(s.holder) free,t.checked,
               min(s.expires_at) FILTER (WHERE NOT s.hold_until_confirmed) wake
        FROM capacity c CROSS JOIN t LEFT JOIN slot s ON (s.kind,s.resource_id)=(c.kind,c.resource_id)
          AND (s.expires_at>t.checked OR s.hold_until_confirmed)
        WHERE (c.kind='user' AND c.resource_id=$1) OR (c.kind='account' AND c.resource_id=capacity_owner($2))
        GROUP BY c.kind,c.resource_id,t.checked
      ), required AS (
        SELECT * FROM occupancy WHERE kind='account' OR $5
      ), scopes(kind,id,ceiling) AS (
        SELECT kind,resource_id,rpm FROM required
        UNION ALL SELECT 'membership',$3::bigint,$4::int WHERE $6
      ), limits AS (
        SELECT * FROM scopes WHERE ceiling>0 AND NOT EXISTS (
          SELECT FROM required WHERE NOT free)
      ), charged AS (
        INSERT INTO rpm_buckets AS bucket
        SELECT kind,id,date_trunc('minute',checked),1 FROM limits,t ORDER BY kind,id
        ON CONFLICT(scope_kind,scope_id,minute_start) DO UPDATE SET used=bucket.used+1
        WHERE bucket.used < (SELECT ceiling FROM limits WHERE kind=bucket.scope_kind AND id=bucket.scope_id)
        RETURNING 1
      )
      SELECT resource_id,free,checked,wake,
        (SELECT count(*) FROM charged)=(SELECT count(*) FROM limits) rate_ok
      FROM required WHERE (SELECT count(*) FROM occupancy)=2
      ORDER BY free,kind DESC LIMIT 1")
        .bind(user).bind(account).bind(membership).bind(group_rpm).bind(admission.needs_user_capacity()).bind(admission.charges_membership())
        .fetch_optional(&mut **tx).await?.ok_or(Error::Denied)?;
    row.rate_ok.then_some(row).ok_or(Error::Rate)
}

pub(super) async fn release(tx: &mut Tx<'_>, lease: Lease, account_only: bool) -> Result<()> {
    sqlx::query(
        "DELETE FROM slot WHERE holder=$1 AND generation=$2 AND (kind='user' OR resource_id=capacity_owner($3))
        AND (NOT $4 OR kind='account')",
    )
    .bind(lease.call.get())
    .bind(lease.generation)
    .bind(lease.account.get())
    .bind(account_only)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Lease renewal has a dedicated connection budget.
#[derive(Clone)]
pub struct PgLeases {
    pub(super) renewal: PgPool,
}

impl PgLeases {
    pub async fn renew(&self, lease: Lease) -> Result<()> {
        let mut tx = self.renewal.begin().await?;
        let (user, waiting, expiry): (i64, bool, Time) = sqlx::query_as(
            "SELECT user_id,state='waiting',expires_at FROM calls WHERE id=$1 AND generation=$2
            AND state IN ('running','waiting') FOR UPDATE",
        )
        .bind(lease.call.get())
        .bind(lease.generation)
        .fetch_one(&mut *tx)
        .await?;
        let ids = [lease.account.get()];
        lock(&mut tx, user, if waiting { &[] } else { &ids }, true).await?;
        let members = sqlx::query(
            "SELECT kind FROM slot WHERE holder=$1 AND generation=$2 AND
             ((kind='user' AND resource_id=$3) OR (kind='account' AND resource_id=capacity_owner($4)))
             ORDER BY kind FOR UPDATE",
        )
        .bind(lease.call.get())
        .bind(lease.generation)
        .bind(user)
        .bind(lease.account.get())
        .fetch_all(&mut *tx)
        .await?;
        let count = if waiting { 1 } else { 2 };
        if members.len() != count {
            return Err(Error::Stale);
        }
        let now: Time = sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&mut *tx)
            .await?;
        if expiry <= now {
            return Err(Error::Stale);
        }
        let r = sqlx::query(
            "UPDATE slot SET expires_at=$3 WHERE holder=$1 AND generation=$2 AND expires_at>$4",
        )
        .bind(lease.call.get())
        .bind(lease.generation)
        .bind(now + TTL)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        if r.rows_affected() != count as u64 {
            return Err(Error::Stale);
        }
        sqlx::query("UPDATE calls SET expires_at=$2 WHERE id=$1")
            .bind(lease.call.get())
            .bind(now + TTL)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}
