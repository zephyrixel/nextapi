use super::*;
use ::ledger::reconciliation::LimitScope;
use application::finance::AccountLimit;
use application::write::Failure;
use commerce::subscription::{self, Grant, ListedWindow};
use core_types::{AccountId, Amount, GroupId, SubscriptionId, UserId};
use sqlx::Row;

/// Reading entitlements does not grant permission to change a subscription.
///
/// ```compile_fail,E0599
/// async fn revoke(read: &storage::PgEntitlements, cmd: application::write::AuthenticatedWrite) {
///     read.set_subscription(cmd, 1, 1, true).await.unwrap();
/// }
/// ```
#[derive(Clone)]
pub struct PgEntitlements {
    pub(super) ordinary: PgPool,
}

pub(super) async fn set_limit(tx: &mut Tx<'_>, grant: i64, limit: Option<Amount>) -> Result<()> {
    // Editing a ceiling does not reset usage. An explicit clear detaches the
    // current generation. Old lines always retain their original foreign key.
    if let Some(amount) = limit {
        let window:i64=sqlx::query_scalar("WITH changed AS (
            UPDATE quota_windows SET ceiling=$2 WHERE id=(SELECT window_id FROM grants WHERE id=$1)
            RETURNING id
        ), created AS (
            INSERT INTO quota_windows(scope_kind,scope_id,generation,starts_at,ceiling)
            SELECT 'invocation',id,revision,now(),$2 FROM grants WHERE id=$1 AND NOT EXISTS (SELECT FROM changed)
            RETURNING id
        ) SELECT id FROM changed UNION ALL SELECT id FROM created")
            .bind(grant).bind(numeric(&amount)).fetch_one(&mut **tx).await?;
        sqlx::query("UPDATE grants SET window_id=$2 WHERE id=$1")
            .bind(grant)
            .bind(window)
            .execute(&mut **tx)
            .await?;
    } else {
        sqlx::query("UPDATE grants SET window_id=NULL WHERE id=$1")
            .bind(grant)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct SubscriptionWindowRow {
    pub user_id: i64,
    pub revision: i64,
    pub revoked: bool,
    pub id: i64,
    pub group_id: i64,
    pub valid_until: Time,
    pub timezone: String,
    pub dimension: String,
    pub starts_at: Time,
    pub ends_at: Time,
    pub ceiling: String,
    pub used: String,
    pub held: String,
}

impl application::finance::AccountLimits for PgEntitlements {
    async fn account_limits(
        &self,
        account: AccountId,
    ) -> std::result::Result<Vec<AccountLimit>, Failure> {
        Ok(sqlx::query(
            "SELECT id,dimension period,ceiling::text FROM hard_limits
             WHERE scope_kind='account' AND scope_id=$1 ORDER BY dimension",
        )
        .bind(account.get())
        .try_map(|row| {
            Ok(AccountLimit {
                id: row.try_get("id")?,
                period: row.try_get("period")?,
                ceiling: row.try_get("ceiling")?,
            })
        })
        .fetch_all(&self.ordinary)
        .await
        .map_err(Error::from)?)
    }
}

#[derive(Clone)]
pub struct PgSubscriptions {
    pub(super) ordinary: PgPool,
}

impl application::subscriptions::Write for PgSubscriptions {
    async fn set_subscription(
        &self,
        write: AuthenticatedWrite,
        subscription: i64,
        expected: i64,
        revoked: bool,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(
            write,
            if revoked {
                "revoke_subscription"
            } else {
                "restore_subscription"
            },
            Some(subscription),
        );
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let (until, current): (Time, bool) = sqlx::query_as(
                "SELECT valid_until, revoked_at IS NOT NULL FROM subscriptions
                 WHERE id=$1 AND revision=$2 FOR UPDATE",
            )
            .bind(w.id)
            .bind(expected)
            .fetch_optional(&mut *w.tx)
            .await
            .map_err(Error::from)?
            .ok_or(Error::Stale)?;
            let now: Time = sqlx::query_scalar("SELECT clock_timestamp()")
                .fetch_one(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            if !subscription::can_set_revoked(now, until, current, revoked) {
                return Err(Error::Stale.into());
            }
            sqlx::query("UPDATE subscriptions SET revision=revision+1,revoked_at=$2 WHERE id=$1")
                .bind(w.id)
                .bind(revoked.then_some(now))
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
        }
        w.commit().await?;
        Ok(())
    }

    async fn subscribe(
        &self,
        write: AuthenticatedWrite,
        grant: Grant,
    ) -> std::result::Result<(SubscriptionId, i64), Failure> {
        let cmd = Command::authenticated(write, "subscribe", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let root = grant_subscription(&mut w.tx, w.id, grant).await?;
            w.set_result(root).await?;
        }
        let revision = sqlx::query_scalar("SELECT revision FROM subscriptions WHERE id=$1")
            .bind(w.id)
            .fetch_one(&mut *w.tx)
            .await
            .map_err(Error::from)?;
        let id = w.id.try_into().map_err(Error::from)?;
        w.commit().await?;
        Ok((id, revision))
    }

    async fn extend_subscription(
        &self,
        write: AuthenticatedWrite,
        subscription: i64,
        expected: i64,
        days: i32,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(write, "extend_subscription", Some(subscription));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            // Copy the final generation, even when that period starts in the future.
            // Follow grant_subscription's wallet-before-plan lock order.
            sqlx::query("SELECT owner_id FROM wallets WHERE owner_id=(SELECT user_id FROM subscriptions WHERE id=$1) FOR UPDATE")
                .bind(w.id).fetch_one(&mut *w.tx).await.map_err(Error::from)?;
            let (user,group,timezone,generation,now,until,revoked):(i64,i64,String,i64,Time,Time,bool)=sqlx::query_as(
                "SELECT user_id,group_id,timezone,generation,now(),valid_until,revoked_at IS NOT NULL FROM subscriptions
                 WHERE id=$1 AND revision=$2 FOR UPDATE")
                .bind(w.id).bind(expected).fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Stale)?;
            if !subscription::can_extend(now, until, revoked) {
                return Err(Error::Stale.into());
            }
            let (daily,weekly,monthly):(String,Option<String>,Option<String>)=sqlx::query_as(
                "SELECT (max(ceiling) FILTER(WHERE dimension='daily'))::text,
                    (max(ceiling) FILTER(WHERE dimension='weekly'))::text,(max(ceiling) FILTER(WHERE dimension='monthly'))::text
                 FROM quota_windows WHERE scope_kind='subscription' AND scope_id=$1 AND generation=$2")
                .bind(w.id).bind(generation).fetch_one(&mut *w.tx).await.map_err(Error::from)?;
            let usd = |s: &str| ::ledger::charge::usd(s).map_err(|_| Error::Invalid);
            let grant = Grant {
                user: user.try_into().map_err(Error::from)?,
                group: group.try_into().map_err(Error::from)?,
                days,
                timezone,
                daily: usd(&daily)?,
                weekly: weekly.as_deref().map(usd).transpose()?,
                monthly: monthly.as_deref().map(usd).transpose()?,
            };
            grant_subscription(&mut w.tx, w.id, grant).await?;
        }
        w.commit().await?;
        Ok(())
    }
}

pub(super) async fn grant_subscription(tx: &mut Tx<'_>, id: i64, grant: Grant) -> Result<i64> {
    let windows = ::ledger::windows::subscription_windows(
        grant.days,
        &grant.daily,
        grant.weekly.as_ref(),
        grant.monthly.as_ref(),
    )
    .ok_or(Error::Invalid)?;
    sqlx::query("SELECT owner_id FROM wallets WHERE owner_id=$1 FOR UPDATE")
        .bind(grant.user.get())
        .fetch_one(&mut **tx)
        .await?;
    let now: Time = sqlx::query_scalar("SELECT now()")
        .fetch_one(&mut **tx)
        .await?;
    let current: Option<(String, Time, bool)> = sqlx::query_as(
        "SELECT timezone,valid_until,revoked_at IS NOT NULL FROM subscriptions
         WHERE user_id=$1 AND group_id=$2 FOR UPDATE",
    )
    .bind(grant.user.get())
    .bind(grant.group.get())
    .fetch_optional(&mut **tx)
    .await?;
    let starts = subscription::grant_start(
        now,
        &grant.timezone,
        current
            .as_ref()
            .map(|(zone, until, revoked)| (zone.as_str(), *until, *revoked)),
    )
    .ok_or(Error::Invalid)?;
    // PostgreSQL adds local calendar days and resolves the resulting instant through its time zone catalog.
    let (root,generation,ends):(i64,i64,Time)=sqlx::query_as(
        "INSERT INTO subscriptions(id,user_id,group_id,timezone,anchor,valid_until)
         SELECT $1,$2,$3,$4,$6,((($6::timestamptz AT TIME ZONE $4)+make_interval(days=>$5)) AT TIME ZONE $4)
         FROM pg_timezone_names WHERE name=$4
         ON CONFLICT(user_id,group_id) DO UPDATE SET anchor=excluded.anchor,valid_until=excluded.valid_until,
            generation=subscriptions.generation+1,revision=subscriptions.revision+1,revoked_at=NULL
         RETURNING id,generation,valid_until",
    ).bind(id).bind(grant.user.get()).bind(grant.group.get()).bind(&grant.timezone).bind(grant.days)
    .bind(starts).fetch_optional(&mut **tx).await?.ok_or(Error::Invalid)?;
    sqlx::query("INSERT INTO subscription_periods VALUES($1,$2,$3,$4)")
        .bind(root)
        .bind(generation)
        .bind(starts)
        .bind(ends)
        .execute(&mut **tx)
        .await?;
    // A one-day entitlement has a single allowance. Longer daily
    // periods turn at midnight. Week and month are anchored at the
    // original local time, including across a DST change.
    sqlx::query("WITH limits AS (
            SELECT * FROM unnest($6::text[],$7::numeric[],$8::integer[],$9::boolean[])
              AS limits(dimension,amount,days,midnight)
        ), bounds AS (
            SELECT dimension,amount,$3::timestamptz t FROM limits WHERE amount IS NOT NULL
            UNION SELECT dimension,amount,$4 FROM limits WHERE amount IS NOT NULL
            UNION SELECT dimension,amount,local_time AT TIME ZONE $5 FROM limits
            CROSS JOIN LATERAL generate_series(
                (CASE WHEN midnight THEN date_trunc('day',$3 AT TIME ZONE $5)
                    ELSE $3 AT TIME ZONE $5 END)+make_interval(days=>days),
                $4 AT TIME ZONE $5,make_interval(days=>days)
            ) local_time WHERE days IS NOT NULL
        ), periods AS (
            SELECT dimension,amount,t,lead(t) OVER(PARTITION BY dimension ORDER BY t) until FROM bounds
        ) INSERT INTO quota_windows(scope_kind,scope_id,dimension,generation,starts_at,ends_at,timezone,anchor,ceiling)
        SELECT 'subscription',$1,dimension,$2,t,until,$5,$3,amount FROM periods
        WHERE until IS NOT NULL AND t>=$3 AND until<=$4")
            .bind(root).bind(generation).bind(starts).bind(ends).bind(grant.timezone)
            .bind(windows.iter().map(|window| window.dimension).collect::<Vec<_>>())
            .bind(windows.iter().map(|window| numeric(window.ceiling)).collect::<Vec<_>>())
            .bind(windows.iter().map(|window| window.step_days).collect::<Vec<_>>())
            .bind(windows.iter().map(|window| window.local_midnight).collect::<Vec<_>>())
            .execute(&mut **tx).await?;
    Ok(root)
}

const LOCK_ACCOUNT: &str = "SELECT resource_id FROM capacity WHERE kind='account' AND resource_id=capacity_owner($1) FOR UPDATE";

#[derive(Clone)]
pub struct PgHardLimits {
    pub(super) ordinary: PgPool,
}

impl application::finance::Limits for PgHardLimits {
    /// Start a new generation. Pending holds and settlements keep their original window.
    async fn reset_account_limit(
        &self,
        write: AuthenticatedWrite,
        account: AccountId,
        previous: i64,
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::authenticated(write, "reset_account_limit", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(LOCK_ACCOUNT)
                .bind(account.get())
                .fetch_one(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            sqlx::query(
                "UPDATE hard_limits SET id=$3,anchor=clock_timestamp()
                WHERE id=$1 AND scope_kind='account' AND scope_id=$2 RETURNING id",
            )
            .bind(previous)
            .bind(account.get())
            .bind(w.id)
            .fetch_optional(&mut *w.tx)
            .await
            .map_err(Error::from)?
            .ok_or(Error::Stale)?;
            sqlx::query(
                "INSERT INTO audit(actor,action,subject) VALUES($1,'account_quota_reset',$2)",
            )
            .bind(w.command.actor)
            .bind(account.get())
            .execute(&mut *w.tx)
            .await
            .map_err(Error::from)?;
        }
        Ok(w.commit().await?)
    }

    async fn add_limit(
        &self,
        write: AuthenticatedWrite,
        scope: LimitScope,
        period: &str,
        ceiling: &Amount,
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::authenticated(write, "create_limit", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let (kind, scope, lock) = match scope {
                LimitScope::Invocation(id) => (
                    "invocation",
                    id.get(),
                    "SELECT id FROM grants WHERE id=$1 AND active FOR UPDATE",
                ),
                LimitScope::Account(id) => ("account", id.get(), LOCK_ACCOUNT),
                LimitScope::Platform(id) => (
                    "platform",
                    id.get(),
                    "SELECT id FROM platforms WHERE id=$1 FOR UPDATE",
                ),
            };
            sqlx::query(lock)
                .bind(scope)
                .fetch_one(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            sqlx::query("INSERT INTO hard_limits(id,scope_kind,scope_id,dimension,ceiling) VALUES($1,$2,$3,$4,$5)")
                .bind(w.id).bind(kind).bind(scope).bind(period).bind(numeric(ceiling)).execute(&mut *w.tx).await.map_err(Error::from)?;
        }
        Ok(w.commit().await?)
    }
}

#[derive(sqlx::FromRow)]
struct SummaryRow {
    dimension: String,
    plans: i64,
    ceiling: String,
    used: String,
    held: String,
}

#[derive(sqlx::FromRow)]
struct DetailRow {
    id: i64,
    user_id: i64,
    group_id: i64,
    revision: i64,
    valid_until: Time,
    revoked: bool,
    timezone: String,
}

#[derive(sqlx::FromRow)]
struct DetailWindowRow {
    dimension: String,
    starts_at: Time,
    ends_at: Time,
    ceiling: String,
    used: String,
    held: String,
}

impl application::subscriptions::Read for PgEntitlements {
    async fn subscriptions(
        &self,
        user: Option<UserId>,
        group: Option<GroupId>,
        before: Option<SubscriptionId>,
    ) -> std::result::Result<Vec<ListedWindow>, Failure> {
        let rows: Vec<SubscriptionWindowRow> = sqlx::query_as(
            "WITH plans AS (
                SELECT * FROM subscriptions
                WHERE ($1::bigint IS NULL OR user_id=$1) AND ($2::bigint IS NULL OR group_id=$2)
                  AND ($3::bigint IS NULL OR id<$3) AND valid_until>now()
                ORDER BY id DESC LIMIT 51
            )
            SELECT s.id,s.user_id,s.revision,s.revoked_at IS NOT NULL revoked,
                   s.group_id,s.valid_until,s.timezone,w.dimension,w.starts_at,w.ends_at,
                   w.ceiling::text,w.used::text,w.held::text
            FROM plans s JOIN quota_windows w ON w.scope_kind='subscription' AND w.scope_id=s.id
            WHERE w.starts_at<=now() AND now()<w.ends_at ORDER BY s.id DESC,w.dimension",
        )
        .bind(user.map(UserId::get))
        .bind(group.map(GroupId::get))
        .bind(before.map(SubscriptionId::get))
        .fetch_all(&self.ordinary)
        .await
        .map_err(Error::from)?;
        rows.into_iter()
            .map(|row| {
                Ok(ListedWindow {
                    user_id: row.user_id.try_into().map_err(Error::from)?,
                    revision: row.revision,
                    revoked: row.revoked,
                    id: row.id.try_into().map_err(Error::from)?,
                    group_id: row.group_id.try_into().map_err(Error::from)?,
                    valid_until: row.valid_until,
                    timezone: row.timezone,
                    dimension: row.dimension,
                    starts_at: row.starts_at,
                    ends_at: row.ends_at,
                    ceiling: row.ceiling,
                    used: row.used,
                    held: row.held,
                })
            })
            .collect()
    }

    async fn subscription_summary(
        &self,
        user: UserId,
    ) -> std::result::Result<Vec<subscription::Summary>, Failure> {
        let rows: Vec<SummaryRow> = sqlx::query_as(
            "SELECT w.dimension,count(*) plans,sum(w.ceiling)::text ceiling,
                    sum(w.used)::text used,sum(w.held)::text held
             FROM subscriptions s JOIN quota_windows w ON w.scope_kind='subscription' AND w.scope_id=s.id
             WHERE s.user_id=$1 AND s.revoked_at IS NULL AND s.valid_until>now()
               AND w.starts_at<=now() AND w.ends_at>now()
             GROUP BY w.dimension ORDER BY w.dimension",
        ).bind(user.get()).fetch_all(&self.ordinary).await.map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(|row| subscription::Summary {
                dimension: row.dimension,
                plans: row.plans,
                ceiling: row.ceiling,
                used: row.used,
                held: row.held,
            })
            .collect())
    }

    async fn subscription_detail(
        &self,
        plan: SubscriptionId,
    ) -> std::result::Result<subscription::Detail, Failure> {
        let mut tx = self.ordinary.begin().await.map_err(Error::from)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(Error::from)?;
        let row: DetailRow = sqlx::query_as(
            "SELECT id,user_id,group_id,revision,valid_until,revoked_at IS NOT NULL revoked,timezone
             FROM subscriptions WHERE id=$1",
        ).bind(plan.get()).fetch_one(&mut *tx).await.map_err(Error::from)?;
        let windows: Vec<DetailWindowRow> = sqlx::query_as(
            "SELECT dimension,starts_at,ends_at,ceiling::text,used::text,held::text
             FROM quota_windows WHERE scope_kind='subscription' AND scope_id=$1
               AND starts_at<=now() AND ends_at>now() ORDER BY dimension",
        )
        .bind(plan.get())
        .fetch_all(&mut *tx)
        .await
        .map_err(Error::from)?;
        tx.commit().await.map_err(Error::from)?;
        Ok(subscription::Detail {
            id: row.id.try_into().map_err(Error::from)?,
            user_id: row.user_id.try_into().map_err(Error::from)?,
            group_id: row.group_id.try_into().map_err(Error::from)?,
            revision: row.revision,
            valid_until: row.valid_until,
            revoked: row.revoked,
            timezone: row.timezone,
            windows: windows
                .into_iter()
                .map(|row| subscription::Window {
                    dimension: row.dimension,
                    starts_at: row.starts_at,
                    ends_at: row.ends_at,
                    ceiling: row.ceiling,
                    used: row.used,
                    held: row.held,
                })
                .collect(),
        })
    }
}
