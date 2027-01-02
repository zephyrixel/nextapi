use super::*;
use ::ledger::{FundingMode, HoldChange, HoldPlan, MeterSpec};
use core_types::{AccountId, CallId, GrantId, GroupId, UserId};
use gateway::chat::{Admit, Invocation, Lease, Permit, Plan, Start};
use sqlx::{Connection, Row};
use tokio::time::Instant;

/// Online admission issues a permit only after commit is acknowledged.
#[derive(Clone)]
pub struct PgAdmission {
    pub(super) ordinary: PgPool,
}

impl PgAdmission {
    pub async fn admit(
        &self,
        cmd: Admit<'_>,
        mut timing: Option<&mut AdmissionTiming>,
    ) -> Result<Start> {
        if cmd.plan.route().meter == MeterSpec::IMAGES {
            return Err(Error::Denied);
        }
        if let Some(t) = timing.as_deref_mut() {
            t.requested = Some(Instant::now());
        }
        let mut connection = self.ordinary.acquire().await?;
        if let Some(t) = timing.as_deref_mut() {
            t.connected = Some(Instant::now());
        }
        let mut tx = connection.begin().await?;
        if let Some(t) = timing.as_deref_mut() {
            t.begun = Some(Instant::now());
        }
        let switching = cmd.previous.is_some();
        match stage(&mut tx, cmd, timing.as_deref_mut()).await? {
            Staged::Full { resource, retry_ms } => {
                if switching {
                    tx.commit().await.map_err(|_| Error::CommitUnknown)?
                } else {
                    tx.rollback().await?
                }
                Ok(Start::Full { resource, retry_ms })
            }
            Staged::Ready(lease, base) => {
                tx.commit().await.map_err(|_| Error::CommitUnknown)?;
                if let Some(t) = timing {
                    t.committed = Some(Instant::now());
                }
                Ok(Start::Granted(Permit::committed(lease, base)))
            }
        }
    }
}

/// Bind a stream to its sole output source before releasing the first byte.
#[derive(Clone)]
pub struct PgOutputBinding {
    pub(super) settlement: PgPool,
}

impl PgOutputBinding {
    pub async fn bind(&self, lease: Lease) -> Result<()> {
        sqlx::query(
            "WITH bound AS (
                UPDATE calls c SET output_attempt=a.id FROM attempts a
                WHERE c.id=$1 AND c.generation=$2 AND c.state='running'
                  AND c.expires_at>clock_timestamp() AND c.output_attempt IS NULL
                  AND a.call_id=c.id AND a.ordinal=c.generation
                  AND a.account_id=$3 AND a.acceptance='intent'
                RETURNING a.id
             )
             UPDATE attempts SET first_output_at=clock_timestamp()
             FROM bound WHERE attempts.id=bound.id RETURNING attempts.id",
        )
        .bind(lease.call.get())
        .bind(lease.generation)
        .bind(lease.account.get())
        .fetch_one(&self.settlement)
        .await?;
        Ok(())
    }
}

/// Monotonic boundaries of one admission attempt. Only populated for a
/// diagnostic request. A refused attempt is discarded by the caller.
#[derive(Default)]
pub struct AdmissionTiming {
    pub requested: Option<Instant>,
    pub connected: Option<Instant>,
    pub begun: Option<Instant>,
    pub validated: Option<Instant>,
    pub locked: Option<Instant>,
    pub counted: Option<Instant>,
    pub reserved: Option<Instant>,
    pub staged: Option<Instant>,
    pub committed: Option<Instant>,
}

#[derive(sqlx::FromRow)]
struct CheckedRow {
    platform: String,
    #[sqlx(flatten)]
    tariff: tariffs::Snapshot,
    membership: i64,
    membership_factor: String,
    frozen_factor: Option<String>,
    cost_multiplier: String,
    margin: i32,
    window_id: Option<i64>,
    group_rpm: i32,
    #[sqlx(flatten)]
    rate: catalog::RateRow,
    valid_until: Option<Time>,
}

struct Checked {
    facts: CheckedRow,
    price_factor: String,
}

impl std::ops::Deref for Checked {
    type Target = CheckedRow;

    fn deref(&self) -> &Self::Target {
        &self.facts
    }
}

impl Checked {
    fn frozen_rate(&self) -> ::ledger::Rate {
        self.rate.domain().with_factor(&self.price_factor)
    }
}

async fn revalidate(
    tx: &mut Tx<'_>,
    plan: &Plan,
    account: AccountId,
    retry: bool,
) -> Result<Checked> {
    let i = plan.invocation();
    // A freezes the price. B rechecks access and the specific association
    // against current rows, even if the original price period has ended.
    // Lock the authorization roots as one small relation. Keeping pricing
    // outside this join bounds the planner's search on cold connections.
    let facts:CheckedRow=sqlx::query_as(concat!("WITH authorized AS MATERIALIZED (
        SELECT k.window_id,m.id membership,coalesce(m.price_factor,1) price_factor,g.min_margin_bps+g.buffer_bps margin,coalesce(m.rpm_override,m.rpm) group_rpm,k.expires_at
        FROM grants k JOIN users u ON u.id=k.user_id
          JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled
          JOIN memberships m ON m.user_id=u.id AND m.group_id=k.group_id
          JOIN groups g ON g.id=m.group_id
        WHERE k.id=$1 AND k.user_id=$2 AND k.group_id=$3 AND k.active AND k.revision=$4
          AND u.enabled AND g.revision=$5 AND ($13 OR NOT g.antigravity_only)
        FOR SHARE OF k,u,m,g,cfg
    )
    SELECT a.platform,tar.*,CASE WHEN tar.enforce_grant_window THEN auth.window_id END window_id,auth.membership,auth.group_rpm,auth.price_factor::text membership_factor,(SELECT price_factor::text FROM quotes WHERE id=$12) frozen_factor,owner.cost_multiplier::text cost_multiplier,auth.margin,p.unit_price::text unit,p.output_unit_price::text output_unit,p.cached_input_unit_price::text cached_unit,p.flex_multiplier::text flex_multiplier,p.denominator,p.factors,p.steps,
        least(auth.expires_at,CASE WHEN NOT $9 THEN least(p.ends_at,
          (SELECT min(starts_at) FROM prices future WHERE future.group_id=$3
            AND future.model=p.model AND future.dimension=p.dimension
            AND (future.priority,-future.id)<(p.priority,-p.id) AND starts_at>now())) END) valid_until
    FROM authorized auth CROSS JOIN prices p
    CROSS JOIN (SELECT $3::bigint AS group_id,now() AS at) tariff_input
    CROSS JOIN LATERAL (", include_str!("tariff_snapshot.sql"), ") tar
    JOIN inference_routes a ON a.model=$8 AND a.id=$6 AND a.group_id=$3
    JOIN accounts owner ON owner.id=a.id
    WHERE p.id=$7 AND p.group_id=$3 AND p.model=$8 AND p.dimension=$10
      AND a.generation IS NOT DISTINCT FROM $11
      AND ($9 OR (p.starts_at<=now() AND NOT EXISTS(
        SELECT FROM prices newer WHERE newer.group_id=$3 AND newer.model=p.model AND newer.dimension=p.dimension
        AND (newer.priority,-newer.id)<(p.priority,-p.id) AND starts_at<=now() AND ends_at>now())))"))
        .bind(i.grant.get()).bind(i.user.get()).bind(i.group.get()).bind(i.revision)
        .bind(plan.route().revision).bind(account.get()).bind(plan.route().price_id.get()).bind(&plan.route().model).bind(retry).bind(plan.route().meter.name()).bind(plan.authorization(account)).bind(i.id.get())
        .bind(i.dedicated)
        .fetch_optional(&mut **tx).await?.ok_or(Error::Stale)?;
    let price_factor = if retry {
        facts.frozen_factor.clone().ok_or(Error::Stale)?
    } else {
        facts.tariff.rounded(&facts.membership_factor)?.to_string()
    };
    if !catalog::supports_margin(&facts.cost_multiplier, Some(&price_factor), facts.margin)? {
        return Err(Error::Stale);
    }
    Ok(Checked {
        facts,
        price_factor,
    })
}

async fn reserve(
    tx: &mut Tx<'_>,
    plan: &Plan,
    checked: &Checked,
    until: Time,
    account: AccountId,
    hold: HoldPlan,
) -> Result<()> {
    let i = plan.invocation();
    let held = numeric(&hold.target);
    let reserved = billing::reserve(
        tx,
        i,
        account,
        checked.window_id,
        checked.tariff.enforce_grant_window,
        &hold,
    )
    .await?;
    let subscription = match reserved.funding {
        ::ledger::Funding::Subscription { root, .. } => Some(root.get()),
        _ => None,
    };
    let lines = sqlx::query(include_str!("reserve.sql"))
        .bind(i.id.get())
        .bind(plan.route().price_id.get())
        .bind(held)
        .bind(plan.route().route_id.get())
        .bind(plan.route().revision)
        .bind(
            plan.excluded()
                .iter()
                .map(|id| id.get())
                .collect::<Vec<_>>(),
        )
        .bind(i.user.get())
        .bind(i.grant.get())
        .bind(i.group.get())
        .bind(&plan.route().model)
        .bind(plan.stream())
        .bind(until)
        .bind(plan.route().meter.name())
        .bind(subscription)
        .bind(reserved.windows)
        .bind(&checked.price_factor)
        .bind(i.revision)
        .bind(plan.affinity())
        .bind(hold.funding == FundingMode::MeterOnly)
        .bind(checked.tariff.revision)
        .bind(checked.tariff.enforce_grant_window)
        .fetch_optional(&mut **tx)
        .await?;
    if lines.is_none() {
        return Err(Error::Denied);
    }
    Ok(())
}

/// Caller has locked the call and policy roots. The database locks and
/// adjusts the original lines, including when only the account changes.
pub(super) async fn adjust_hold(
    tx: &mut Tx<'_>,
    id: CallId,
    rate: &::ledger::Rate,
    bound: u32,
    change: HoldChange,
) -> Result<()> {
    let plan = ::ledger::change_hold(rate, bound, change).map_err(|_| Error::Invalid)?;
    billing::adjust(tx, id.get(), plan).await
}

impl PgAdmission {
    pub async fn authenticate(
        &self,
        digest: &[u8],
        source: std::net::IpAddr,
        dedicated: bool,
    ) -> Result<Invocation> {
        let row = sqlx::query(
            "SELECT nextval('entity_id') call_id,k.user_id,k.id,k.group_id,k.revision,
                    k.channel_supported,c.platform
             FROM active_grant($1,$2::text::inet,$3) k
             LEFT JOIN channels c ON c.group_id=k.group_id",
        )
        .bind(digest)
        .bind(source.to_canonical().to_string())
        .bind(dedicated)
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Authentication)?;
        if !row.try_get::<bool, _>("channel_supported")? {
            return Err(Error::Denied);
        }
        invocation(row, dedicated)
    }
}

pub(super) fn invocation(row: sqlx::postgres::PgRow, dedicated: bool) -> Result<Invocation> {
    let platform: Option<&str> = row.try_get("platform")?;
    Ok(Invocation {
        id: CallId::try_from(row.try_get::<i64, _>("call_id")?)?,
        user: UserId::try_from(row.try_get::<i64, _>("user_id")?)?,
        grant: GrantId::try_from(row.try_get::<i64, _>("id")?)?,
        group: GroupId::try_from(row.try_get::<i64, _>("group_id")?)?,
        channel: platform.and_then(|name| name.parse().ok()),
        revision: row.try_get("revision")?,
        dedicated,
    })
}

/// Online attempts and queued media share the same lock order.
/// The caller owns the transaction and the decision to commit.
pub(super) async fn stage(
    tx: &mut Tx<'_>,
    cmd: Admit<'_>,
    mut timing: Option<&mut AdmissionTiming>,
) -> Result<Staged> {
    let Admit { plan, previous } = cmd;
    let i = plan.invocation();
    let user = i.user.get();
    let id = i.id.get();
    let account = plan.candidate(previous).ok_or(Error::Denied)?;
    let mut ids = vec![account.get()];
    let mut waiting = false;
    if let Some(old) = previous {
        if old.call != i.id || old.generation != 1 || old.account == account {
            return Err(Error::Conflict);
        }
        waiting=sqlx::query_scalar("SELECT c.state='waiting' FROM calls c JOIN attempts a ON a.call_id=c.id AND a.ordinal=c.generation
                WHERE c.id=$1 AND c.generation=$2 AND c.state IN ('running','waiting') AND c.output_attempt IS NULL
                 AND a.account_id=$3 AND c.grant_id=$4 AND c.user_id=$5
                 AND EXISTS (SELECT FROM quotes WHERE id=c.id AND price_id=$6) FOR UPDATE OF c")
                .bind(id).bind(old.generation).bind(old.account.get()).bind(i.grant.get()).bind(user).bind(plan.route().price_id.get()).fetch_one(&mut **tx).await?;
        ids.push(old.account.get());
    }
    // Lock the scope first, then take a fresh READ COMMITTED snapshot
    // after waiting for capacity. Never issue a permit from queued facts.
    sqlx::query("SELECT 1 FROM groups WHERE id=$1 FOR SHARE")
        .bind(i.group.get())
        .fetch_one(&mut **tx)
        .await?;
    // A duplicate remains a conflict even if the first turn spent the
    // remaining balance. A denied or queued A rolls its claim back.
    if let (None, Some(turn)) = (previous, plan.turn_digest()) {
        sqlx::query("INSERT INTO socket_turns(grant_id,turn_digest,call_id) VALUES($1,$2,$3)")
            .bind(i.grant.get())
            .bind(turn)
            .bind(i.id.get())
            .execute(&mut **tx)
            .await?;
    }
    if let Some(t) = timing.as_deref_mut() {
        t.validated = Some(Instant::now());
    }
    slots::lock(tx, user, &ids, false).await?;
    let checked = revalidate(tx, plan, account, previous.is_some()).await?;
    if let Some(t) = timing.as_deref_mut() {
        t.locked = Some(Instant::now());
    }
    let base = std::time::Instant::now();
    let (u, a) = slots::snapshot(
        tx,
        user,
        account.get(),
        checked.membership,
        checked.group_rpm,
        if previous.is_some() {
            pool::capacity::Admission::Switch
        } else {
            pool::capacity::Admission::First
        },
    )
    .await?;
    if let Some(t) = timing.as_deref_mut() {
        t.counted = Some(Instant::now());
    }
    if checked.valid_until.is_some_and(|end| end <= u.checked) {
        return Err(Error::Stale);
    }
    if let Some(old) = previous {
        sqlx::query("SELECT 1 FROM slot WHERE kind='user' AND resource_id=$1 AND holder=$2 AND generation=$3 AND expires_at>clock_timestamp() FOR UPDATE")
                .bind(user).bind(id).bind(old.generation).fetch_one(&mut **tx).await?;
        if !waiting {
            sqlx::query("UPDATE attempts SET acceptance='rejected',cause=coalesce(cause,'before_execution'),finished_at=clock_timestamp(),cost=0 WHERE call_id=$1 AND ordinal=$2 AND acceptance='intent' RETURNING id")
                    .bind(id).bind(old.generation).fetch_one(&mut **tx).await?;
            slots::release(tx, old, true).await?;
        }
    }
    if (!u.free && previous.is_none()) || !a.free {
        let full = if !u.free && previous.is_none() {
            &u
        } else {
            &a
        };
        if previous.is_some() && !waiting {
            sqlx::query("UPDATE calls SET state='waiting' WHERE id=$1")
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
        return Ok(Staged::Full {
            resource: full.resource_id.try_into()?,
            retry_ms: full.retry_ms(),
        });
    }
    let until = u.checked + slots::TTL;
    let lease = Lease {
        call: i.id,
        generation: if previous.is_some() { 2 } else { 1 },
        account,
    };
    let rate = checked.frozen_rate();
    if previous.is_none() {
        let funding = if checked.tariff.usage_only {
            FundingMode::MeterOnly
        } else {
            FundingMode::Billable
        };
        let hold = ::ledger::reserve(&rate, plan.bound(), plan.route().meter, funding)
            .map_err(|_| Error::Invalid)?;
        reserve(tx, plan, &checked, until, account, hold).await?;
    } else {
        adjust_hold(tx, i.id, &rate, plan.bound(), HoldChange::Replace(account)).await?;
        sqlx::query("UPDATE calls SET generation=$2,state='running',expires_at=$3 WHERE id=$1")
            .bind(id)
            .bind(lease.generation)
            .bind(until)
            .execute(&mut **tx)
            .await?;
    }
    if let Some(t) = timing.as_deref_mut() {
        t.reserved = Some(Instant::now());
    }
    if checked.platform == "grok" {
        grok::admit(tx, plan, lease).await?;
    }
    // Issue one intent only if both same-generation claims succeeded.
    sqlx::query(
        "WITH owned AS (
                INSERT INTO slot(kind,resource_id,holder,generation,expires_at) VALUES
                ('account',capacity_owner($3),$1,$2,$6),('user',$7,$1,$2,$6)
                ON CONFLICT(kind,resource_id,holder) DO UPDATE SET generation=$2,expires_at=$6
                WHERE slot.generation=$2-1 AND slot.expires_at>clock_timestamp() RETURNING 1
            )
            INSERT INTO attempts(call_id,ordinal,account_id,multiplier,acceptance,binding_id)
            SELECT $1,$2,a.id,a.cost_multiplier,'intent',h.binding_id FROM accounts a
            LEFT JOIN account_authorizations h ON h.account_id=coalesce(a.parent_id,a.id)
                AND h.generation=$8
            JOIN account_groups ag ON ag.account_id=a.id
            WHERE a.id=$3 AND a.enabled AND ag.group_id=$5 AND (SELECT count(*) FROM owned)=2
              AND ($8 IS NULL OR h.binding_id IS NOT NULL)
              AND clock_timestamp()<$4 RETURNING id",
    )
    .bind(id)
    .bind(lease.generation)
    .bind(account.get())
    .bind(checked.valid_until.unwrap_or(until).min(until))
    .bind(i.group.get())
    .bind(until)
    .bind(user)
    .bind(plan.authorization(account))
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(Error::Stale)?;
    if let Some(t) = timing {
        t.staged = Some(Instant::now());
    }
    Ok(Staged::Ready(lease, base))
}

impl From<core_types::IdError> for Error {
    fn from(_: core_types::IdError) -> Self {
        Self::Invalid
    }
}

pub(super) enum Staged {
    Full {
        resource: core_types::CapacityId,
        retry_ms: u64,
    },
    Ready(Lease, std::time::Instant),
}
