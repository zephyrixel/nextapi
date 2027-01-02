use super::*;
use ::ledger::reconciliation::LimitScope;
use application::finance::AccountLimit;
use application::write::Failure;
use commerce::subscription::{self, Detail, Grant};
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

impl PgEntitlements {
    pub async fn account_limits(self, account: AccountId) -> Result<Vec<AccountLimit>> {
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
        .await?)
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
            let starts = subscription::extension_start(now, until, revoked).ok_or(Error::Stale)?;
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
            issue_period(&mut w.tx, w.id, &grant, starts).await?;
        }
        w.commit().await?;
        Ok(())
    }
}

pub(super) async fn grant_subscription(tx: &mut Tx<'_>, id: i64, grant: Grant) -> Result<i64> {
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
    issue_period(tx, id, &grant, starts).await
}

/// The wallet and any existing plan are locked. Append a generation without
/// modifying historical windows that may still have live reservations.
async fn issue_period(tx: &mut Tx<'_>, id: i64, grant: &Grant, starts: Time) -> Result<i64> {
    let windows = grant.windows().ok_or(Error::Invalid)?;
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
            .bind(root).bind(generation).bind(starts).bind(ends).bind(&grant.timezone)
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
            ::ledger::hard_hours(period).ok_or(Error::Invalid)?;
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

// The plan and its current windows come from one statement snapshot. The
// list omits plans without an open window, while detail can show expired plans.
fn detail(row: sqlx::postgres::PgRow) -> Result<Detail> {
    type Window = (String, Time, Time, String, String, String);
    let windows: Option<Vec<Window>> = row.try_get("windows")?;
    Ok(Detail {
        id: row.try_get::<i64, _>("id")?.try_into()?,
        user_id: row.try_get::<i64, _>("user_id")?.try_into()?,
        group_id: row.try_get::<i64, _>("group_id")?.try_into()?,
        revision: row.try_get("revision")?,
        valid_until: row.try_get("valid_until")?,
        revoked: row.try_get("revoked")?,
        timezone: row.try_get("timezone")?,
        windows: windows
            .unwrap_or_default()
            .into_iter()
            .map(
                |(dimension, starts_at, ends_at, ceiling, used, held)| subscription::Window {
                    dimension,
                    starts_at,
                    ends_at,
                    ceiling,
                    used,
                    held,
                },
            )
            .collect(),
    })
}

impl application::subscriptions::Read for PgEntitlements {
    async fn subscriptions(
        &self,
        user: Option<UserId>,
        group: Option<GroupId>,
        before: Option<SubscriptionId>,
    ) -> std::result::Result<Vec<Detail>, Failure> {
        sqlx::query(include_str!("subscriptions.sql"))
            .bind(user.map(UserId::get))
            .bind(group.map(GroupId::get))
            .bind(before.map(SubscriptionId::get))
            .bind(None::<i64>)
            .fetch_all(&self.ordinary)
            .await
            .map_err(Error::from)?
            .into_iter()
            .map(|row| detail(row).map_err(Into::into))
            .collect()
    }

    async fn subscription_summary(
        &self,
        user: UserId,
    ) -> std::result::Result<Vec<subscription::Summary>, Failure> {
        Ok(sqlx::query(
            "SELECT w.dimension,count(*) plans,sum(w.ceiling)::text ceiling,
                    sum(w.used)::text used,sum(w.held)::text held
             FROM subscriptions s JOIN quota_windows w ON w.scope_kind='subscription' AND w.scope_id=s.id
             WHERE s.user_id=$1 AND s.revoked_at IS NULL AND s.valid_until>now()
               AND w.starts_at<=now() AND w.ends_at>now()
             GROUP BY w.dimension ORDER BY w.dimension",
        ).bind(user.get()).try_map(|row| Ok(subscription::Summary {
            dimension: row.try_get("dimension")?,
            plans: row.try_get("plans")?,
            ceiling: row.try_get("ceiling")?,
            used: row.try_get("used")?,
            held: row.try_get("held")?,
        })).fetch_all(&self.ordinary).await.map_err(Error::from)?)
    }

    async fn subscription_detail(
        &self,
        plan: SubscriptionId,
    ) -> std::result::Result<subscription::Detail, Failure> {
        let row = sqlx::query(include_str!("subscriptions.sql"))
            .bind(None::<i64>)
            .bind(None::<i64>)
            .bind(None::<i64>)
            .bind(plan.get())
            .fetch_one(&self.ordinary)
            .await
            .map_err(Error::from)?;
        Ok(detail(row)?)
    }
}
