use super::*;
use core_types::{AccountId, CallId, GrantId, GroupId, UserId};
use gateway::chat::{Invocation, Lease, Permit, Plan, Start};
use tokio::time::Instant;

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
struct Checked {
    membership: i64,
    window_id: Option<i64>,
    group_rpm: i32,
    #[sqlx(flatten)]
    rate: catalog::Rate,
    valid_until: Option<Time>,
}

async fn revalidate(
    tx: &mut Tx<'_>,
    plan: &Plan,
    account: AccountId,
    retry: bool,
) -> Result<Checked> {
    let i = &plan.invocation;
    // A freezes the price. B rechecks access and the specific association
    // against current rows, even if the original price period has ended.
    // Lock the authorization roots as one small relation. Keeping pricing
    // outside this join bounds the planner's search on cold connections.
    sqlx::query_as("WITH authorized AS MATERIALIZED (
        SELECT k.window_id,m.id membership,m.rpm group_rpm,k.expires_at
        FROM grants k JOIN users u ON u.id=k.user_id
          JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled
          JOIN memberships m ON m.user_id=u.id AND m.group_id=k.group_id
          JOIN groups g ON g.id=m.group_id
          JOIN channels ch ON ch.group_id=g.id AND ch.platform=$11
        WHERE k.id=$1 AND k.user_id=$2 AND k.group_id=$3 AND k.active AND k.revision=$4
          AND u.enabled AND ($9 OR g.revision=$5)
        FOR SHARE OF k,u,m,g,cfg
    )
    SELECT auth.window_id,auth.membership,auth.group_rpm,p.unit_price::text unit,p.output_unit_price::text output_unit,p.cached_input_unit_price::text cached_unit,p.flex_multiplier::text flex_multiplier,p.denominator,p.factors,p.steps,
        least(auth.expires_at,CASE WHEN NOT $9 THEN least(p.ends_at,
          (SELECT min(starts_at) FROM prices future WHERE future.group_id=$3
            AND future.model=p.model AND future.dimension=p.dimension
            AND (future.priority,-future.id)<(p.priority,-p.id) AND starts_at>now())) END) valid_until
    FROM authorized auth CROSS JOIN prices p
    WHERE p.id=$7 AND p.group_id=$3 AND p.model=$8 AND p.dimension=$10
      AND EXISTS(SELECT FROM accounts a JOIN account_groups ag ON ag.account_id=a.id
        WHERE a.id=$6 AND a.enabled AND ag.group_id=$3)
      AND ($9 OR (p.starts_at<=now() AND NOT EXISTS(
        SELECT FROM prices newer WHERE newer.group_id=$3 AND newer.model=p.model AND newer.dimension=p.dimension
        AND (newer.priority,-newer.id)<(p.priority,-p.id) AND starts_at<=now() AND ends_at>now())))")
        .bind(i.grant.get()).bind(i.user.get()).bind(i.group.get()).bind(i.revision)
        .bind(plan.revision).bind(account.get()).bind(plan.price).bind(&plan.model).bind(retry).bind(plan.dimension).bind(&plan.platform)
        .fetch_optional(&mut **tx).await?.ok_or(Error::Stale)
}

async fn reserve(
    tx: &mut Tx<'_>,
    plan: &Plan,
    checked: &Checked,
    until: Time,
    account: AccountId,
) -> Result<()> {
    let i = &plan.invocation;
    let amount = checked.rate.maximum(plan.bound)?;
    let held = numeric(&amount);
    // A denied reservation returns no row, so no quote or hold can be
    // created. Returning Denied rolls back all partial debits and RPM.
    let lines = sqlx::query(include_str!("reserve.sql"))
        .bind(i.id.get())
        .bind(plan.price)
        .bind(held)
        .bind(plan.route)
        .bind(plan.revision)
        .bind(&plan.excluded)
        .bind(i.user.get())
        .bind(i.grant.get())
        .bind(i.group.get())
        .bind(&plan.model)
        .bind(plan.stream)
        .bind(until)
        .bind(checked.window_id)
        .bind(plan.dimension)
        .bind(account.get())
        .execute(&mut **tx)
        .await?;
    if lines.rows_affected() == 0 {
        return Err(Error::Denied);
    }
    Ok(())
}

impl PgStore {
    pub async fn authenticate(&self, digest: &[u8]) -> Result<Invocation> {
        let (id,user,grant,group,revision):(i64,i64,i64,i64,i64)=sqlx::query_as("SELECT nextval('entity_id'),k.user_id,k.id,k.group_id,k.revision
            FROM grants k JOIN users u ON u.id=k.user_id WHERE k.digest=$1 AND k.active AND u.enabled AND (k.expires_at IS NULL OR k.expires_at>now())")
            .bind(digest).fetch_optional(&self.ordinary).await?.ok_or(Error::Authentication)?;
        Ok(Invocation {
            id: CallId::try_from(id)?,
            user: UserId::try_from(user)?,
            grant: GrantId::try_from(grant)?,
            group: GroupId::try_from(group)?,
            revision,
        })
    }

    pub async fn plan(
        &self,
        invocation: Invocation,
        model: String,
        stream: bool,
        bound: u32,
    ) -> Result<Plan> {
        self.plan_for(invocation, model, stream, bound, "total_tokens")
            .await
    }

    pub(super) async fn plan_for(
        &self,
        invocation: Invocation,
        model: String,
        stream: bool,
        bound: u32,
        dimension: &'static str,
    ) -> Result<Plan> {
        let c = self
            .catalog_for(invocation.group.get(), &model, None, dimension)
            .await?;
        if c.selection.candidates.is_empty() {
            return Err(Error::Denied);
        }
        Ok(Plan {
            platform: c.platform,
            turn_digest: None,
            invocation,
            model,
            stream,
            price: c.price,
            route: c.route,
            revision: c.revision,
            candidates: c.selection.candidates,
            excluded: c
                .selection
                .excluded
                .into_iter()
                .map(AccountId::get)
                .collect(),
            bound,
            dimension,
        })
    }

    pub async fn admit(
        &self,
        plan: &Plan,
        previous: Option<Lease>,
        mut timing: Option<&mut AdmissionTiming>,
    ) -> Result<Start> {
        if plan.dimension != "total_tokens" {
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
        match Self::stage(&mut tx, plan, previous, timing.as_deref_mut()).await? {
            Admission::Full { resource, retry_ms } => {
                if previous.is_some() {
                    tx.commit().await.map_err(|_| Error::CommitUnknown)?
                } else {
                    tx.rollback().await?
                }
                Ok(Start::Full { resource, retry_ms })
            }
            Admission::Granted(lease, base) => {
                tx.commit().await.map_err(|_| Error::CommitUnknown)?;
                if let Some(t) = timing {
                    t.committed = Some(Instant::now());
                }
                Ok(Start::Granted(Permit::committed(lease, base)))
            }
        }
    }

    /// A, B and a queued image share the same lock order. This intermediate
    /// result is deliberately not an execution permit.
    pub(super) async fn stage(
        tx: &mut Tx<'_>,
        plan: &Plan,
        previous: Option<Lease>,
        mut timing: Option<&mut AdmissionTiming>,
    ) -> Result<Admission> {
        let i = &plan.invocation;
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
                .bind(id).bind(old.generation).bind(old.account.get()).bind(i.grant.get()).bind(user).bind(plan.price).fetch_one(&mut **tx).await?;
            ids.push(old.account.get());
        }
        let checked = revalidate(tx, plan, account, previous.is_some()).await?;
        // A duplicate remains a conflict even if the first turn spent the
        // remaining balance. A denied or queued A rolls its claim back.
        if let (None, Some(turn)) = (previous, &plan.turn_digest) {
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
            previous.is_some(),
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
                sqlx::query("UPDATE attempts SET acceptance='rejected',cause='before_execution',finished_at=now(),cost=0 WHERE call_id=$1 AND ordinal=$2 AND acceptance='intent' RETURNING id")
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
            return Ok(Admission::Full {
                resource: full.resource_id,
                retry_ms: full.retry_ms(),
            });
        }
        let until = u.checked + slots::TTL;
        let lease = Lease {
            call: i.id,
            generation: if previous.is_some() { 2 } else { 1 },
            account,
        };
        if previous.is_none() {
            reserve(tx, plan, &checked, until, account).await?;
        } else {
            let switched: bool = sqlx::query_scalar("SELECT adjust_hold($1,$2,$3)")
                .bind(id)
                .bind(numeric(&checked.rate.maximum(plan.bound)?))
                .bind(account.get())
                .fetch_one(&mut **tx)
                .await?;
            if !switched {
                return Err(Error::Denied);
            }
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
        // Issue one intent only if both same-generation claims succeeded.
        sqlx::query(
            "WITH owned AS (
                INSERT INTO slot(kind,resource_id,holder,generation,expires_at) VALUES
                ('account',$3,$1,$2,$6),('user',$7,$1,$2,$6)
                ON CONFLICT(kind,resource_id,holder) DO UPDATE SET generation=$2,expires_at=$6
                WHERE slot.generation=$2-1 AND slot.expires_at>clock_timestamp() RETURNING 1
            )
            INSERT INTO attempts(call_id,ordinal,account_id,multiplier,acceptance)
            SELECT $1,$2,a.id,a.cost_multiplier,'intent' FROM accounts a
            JOIN account_groups ag ON ag.account_id=a.id
            WHERE a.id=$3 AND a.enabled AND ag.group_id=$5 AND (SELECT count(*) FROM owned)=2
              AND clock_timestamp()<$4 RETURNING id",
        )
        .bind(id)
        .bind(lease.generation)
        .bind(account.get())
        .bind(checked.valid_until.unwrap_or(until).min(until))
        .bind(i.group.get())
        .bind(until)
        .bind(user)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error::Stale)?;
        if let Some(t) = timing {
            t.staged = Some(Instant::now());
        }
        Ok(Admission::Granted(lease, base))
    }

    pub async fn bind_output(&self, lease: Lease) -> Result<()> {
        sqlx::query("UPDATE calls c SET output_attempt=a.id FROM attempts a WHERE c.id=$1 AND c.generation=$2 AND c.state='running'
            AND c.expires_at>clock_timestamp() AND a.call_id=c.id AND a.ordinal=c.generation AND a.account_id=$3 AND a.acceptance='intent' AND c.output_attempt IS NULL RETURNING c.id")
            .bind(lease.call.get()).bind(lease.generation).bind(lease.account.get()).fetch_one(&self.settlement).await?;
        Ok(())
    }
}
impl From<core_types::IdError> for Error {
    fn from(_: core_types::IdError) -> Self {
        Self::Invalid
    }
}

pub(super) enum Admission {
    Full { resource: i64, retry_ms: u64 },
    Granted(Lease, std::time::Instant),
}
