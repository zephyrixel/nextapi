use super::*;

use ::ledger::{CallDebit, CallQuote, Funding, MeterSpec};
use core_types::{AccountId, Amount, CallId, GroupId, SubscriptionId, UserId};
use gateway::chat::{Finish, Lease, Proof, ServiceTier, Usage};
use gateway::{CallState, FinishAction, FinishSource, TransitionError};

#[derive(sqlx::FromRow)]
struct RootRow {
    usage_only: bool,
    #[sqlx(rename = "dimension", try_from = "String")]
    meter: MeterSpec,
    user_id: i64,
    group_id: i64,
    subscription_id: Option<i64>,
    state: String,
    generation: i64,
    attempt: i64,
    account_id: i64,
    #[sqlx(flatten)]
    rate: catalog::RateRow,
    customer_factor: String,
    account_multiplier: String,
    units: Option<i64>,
    bound: bool,
    expired: bool,
}

pub(super) struct Root {
    user: UserId,
    state: CallState,
    pub(super) lease: Lease,
    attempt: i64,
    quote: CallQuote,
    units: Option<i64>,
    bound: bool,
    expired: bool,
}

impl Root {
    pub(super) async fn lock(tx: &mut Tx<'_>, call: i64) -> Result<Self> {
        let row: RootRow = sqlx::query_as(
            "SELECT q.usage_only,c.dimension,q.subscription_id,c.user_id,c.group_id,c.state,
            c.generation,a.id attempt,a.account_id,p.unit_price::text unit,
            p.output_unit_price::text output_unit,p.cached_input_unit_price::text cached_unit,
            p.flex_multiplier::text flex_multiplier,p.denominator,p.factors,p.steps,
            q.price_factor::text customer_factor,a.multiplier::text account_multiplier,c.units,
            c.output_attempt IS NOT NULL bound,c.expires_at<=clock_timestamp() expired
            FROM calls c JOIN attempts a ON a.call_id=c.id AND a.ordinal=c.generation
            JOIN quotes q ON q.id=c.id JOIN prices p ON p.id=q.price_id AND p.dimension=c.dimension WHERE c.id=$1 FOR UPDATE OF c")
            .bind(call)
            .fetch_one(&mut **tx)
            .await?;
        let user = UserId::try_from(row.user_id)?;
        let funding = match (row.usage_only, row.subscription_id) {
            (true, None) => Funding::MeterOnly,
            (false, None) => Funding::Wallet(user),
            (false, Some(id)) => Funding::Subscription {
                user,
                group: GroupId::try_from(row.group_id)?,
                root: SubscriptionId::try_from(id)?,
            },
            (true, Some(_)) => return Err(Error::Invalid),
        };
        Ok(Self {
            user,
            state: row.state.parse().map_err(|_| Error::Invalid)?,
            lease: Lease {
                call: CallId::try_from(call)?,
                generation: row.generation,
                account: AccountId::try_from(row.account_id)?,
            },
            attempt: row.attempt,
            quote: CallQuote {
                meter: row.meter,
                rate: row.rate.into(),
                customer_factor: row.customer_factor,
                account_multiplier: row.account_multiplier,
                funding,
            },
            units: row.units,
            bound: row.bound,
            expired: row.expired,
        })
    }

    // FOR UPDATE may see the winner's updated call while a subquery in
    // the same statement still sees pre-commit evidence. Use a fresh snapshot.
    async fn evidence(&self, tx: &mut Tx<'_>) -> Result<Option<Usage>> {
        if self.state != CallState::Settled {
            return Ok(None);
        }
        #[derive(sqlx::FromRow)]
        struct Observation {
            units: i64,
            input_units: Option<i64>,
            service_tier: Option<String>,
            cached_input: Option<i64>,
            cache_written: Option<i64>,
        }
        let row: Observation = sqlx::query_as(
            "SELECT units,input_units,service_tier,cached_input,cache_written FROM observations
             WHERE attempt_id=$1 AND evidence_no=1 AND dimension=$2",
        )
        .bind(self.attempt)
        .bind(self.quote.meter.evidence())
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error::Conflict)?;
        if self.units != Some(row.units) {
            return Err(Error::Conflict);
        }
        let units = |n| u32::try_from(n).map_err(|_| Error::Invalid);
        Ok(Some(Usage {
            total: units(row.units)?,
            input: row.input_units.map(units).transpose()?,
            tier: row
                .service_tier
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(|_| Error::Invalid)?,
            cached_input: row.cached_input.map(units).transpose()?,
            cache_written: row.cache_written.map(units).transpose()?,
        }))
    }

    async fn finalize_funds(&self, tx: &mut Tx<'_>, usage: Option<&Amount>) -> Result<()> {
        sqlx::query("SELECT finalize_funds($1,$2,$3)")
            .bind(self.lease.call.get())
            .bind(self.user.get())
            .bind(usage.map(numeric))
            .execute(&mut **tx)
            .await?;
        Ok(())
    }
}

/// Only a new transition returns a state. A replay must not append history
/// or apply an object change a second time.
pub(super) async fn apply(
    tx: &mut Tx<'_>,
    root: &Root,
    cmd: Finish,
    source: FinishSource,
) -> Result<Option<CallState>> {
    let id = root.lease.call.get();
    let action = root
        .state
        .finish(
            root.lease,
            root.bound,
            root.evidence(tx).await?,
            cmd,
            source,
        )
        .map_err(|err| match err {
            TransitionError::Stale => Error::Stale,
            TransitionError::Conflict => Error::Conflict,
        })?;
    let review = source == FinishSource::Manual;
    if review && root.quote.meter == MeterSpec::IMAGES {
        sqlx::query("UPDATE image_jobs SET state='failed' WHERE call_id=$1 AND state='review'")
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    if root.quote.meter == MeterSpec::CACHE {
        if action == FinishAction::Release {
            sqlx::query("UPDATE provider_objects SET modifying=NULL WHERE modifying=$1")
                .bind(id)
                .execute(&mut **tx)
                .await?;
        } else if review {
            // Manual confirmation proves the charge but supplies no remote
            // expiry. Retire the affected name instead of reusing stale data.
            sqlx::query("DELETE FROM provider_objects WHERE modifying=$1")
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
    }
    let mut billed = None;
    let mut spent = None;
    let mut subscription = None;
    let (state, acceptance, usage) = match action {
        FinishAction::Replay => return Ok(None),
        FinishAction::Settle(n) => {
            let plan = ::ledger::settle(&root.quote, gateway::meter::usage(n))
                .map_err(|_| Error::Invalid)?;
            root.finalize_funds(tx, Some(&plan.window_usage)).await?;
            match plan.debit {
                Some(CallDebit::Wallet(change)) => {
                    ledger::post(tx, root.user.get(), "call", id, "usage", &change).await?;
                }
                Some(CallDebit::Subscription(change)) => subscription = Some(numeric(&change)),
                None => {}
            }
            spent = Some(numeric(&plan.account_cost));
            billed = Some(numeric(&plan.customer_charge));
            (CallState::Settled, "accepted", Some(n))
        }
        FinishAction::Release => {
            root.finalize_funds(tx, None).await?;
            spent = Some(0.into());
            (CallState::Released, "rejected", None)
        }
        FinishAction::Review => {
            sqlx::query("INSERT INTO reviews(call_id,reason) VALUES($1,$2)")
                .bind(id)
                .bind(cmd.cause)
                .execute(&mut **tx)
                .await?;
            sqlx::query("INSERT INTO work(action_kind,business_id,step,available_at) SELECT 'review',id,1,release_by FROM holds WHERE id=$1")
                .bind(id).execute(&mut **tx).await?;
            (CallState::Review, "unknown", None)
        }
    };
    // For JSON the complete response is still private. Bind its one source
    // atomically with C. Streams have already bound before their first byte.
    // A segment can commit while C is waiting for the call lock. Check the
    // bound attempt again in this statement's fresh snapshot, including
    // provider completions. A mismatch rolls back the entire settlement.
    sqlx::query(include_str!("finish.sql"))
        .bind(root.attempt)
        .bind(acceptance)
        .bind(spent)
        .bind(cmd.cause)
        .bind(usage.map(|n| i64::from(n.total)))
        .bind(if review { "review" } else { "provider" })
        .bind(state.as_str())
        .bind(billed)
        .bind(review)
        .bind(root.quote.meter.evidence())
        .bind(root.lease.account.get())
        .bind(subscription)
        .bind(usage.and_then(|n| n.input).map(i64::from))
        .bind(root.bound)
        .bind(usage.and_then(|n| n.tier).map(ServiceTier::as_str))
        .bind(usage.and_then(|n| n.cached_input).map(i64::from))
        .bind(usage.and_then(|n| n.cache_written).map(i64::from))
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error::Conflict)?;
    Ok(Some(state))
}

/// Adjust the active attempt's reservation under the original call lock.
#[derive(Clone)]
pub struct PgHoldChanges {
    pub(super) ordinary: PgPool,
}

impl PgHoldChanges {
    /// Raise the cumulative bound before the next billable segment. Repeating
    /// a confirmed bound (including after an uncertain commit) adds nothing.
    pub async fn extend_hold(
        &self,
        lease: Lease,
        units: u32,
        confirmed: Option<Usage>,
    ) -> Result<()> {
        let id = lease.call.get();
        let mut tx = self.ordinary.begin().await?;
        let root = Root::lock(&mut tx, id).await?;
        if root.lease != lease || root.expired || root.state != CallState::Running {
            return Err(Error::Stale);
        }
        if root.bound != confirmed.is_some() {
            return Err(Error::Conflict);
        }
        // Increasing an existing liability is a fresh authorization decision.
        // A detached identity window may still settle, but cannot fund more work.
        let (valid_until, grant, platform): (Time, i64, i64) = sqlx::query_as(
            "SELECT least(c.expires_at,k.expires_at), k.id, p.id
             FROM calls c JOIN grants k ON k.id=c.grant_id JOIN users u ON u.id=c.user_id
             JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled
             JOIN account_groups ag ON ag.group_id=c.group_id AND ag.account_id=$2
             JOIN accounts a ON a.id=ag.account_id AND a.enabled
             JOIN accounts root ON root.id=coalesce(a.parent_id,a.id) AND root.enabled
             JOIN platforms p ON p.name=a.platform
             WHERE c.id=$1 AND k.active AND u.enabled AND k.user_id=c.user_id AND k.group_id=c.group_id
               AND (NOT (SELECT enforce_grant_window FROM quotes WHERE id=$1) OR k.window_id IS NOT DISTINCT FROM (
                 SELECT w.id FROM hold_lines l JOIN quota_windows w ON w.id=l.window_id
                 WHERE l.hold_id=c.id AND w.scope_kind='invocation' AND w.dimension='charge'))
             FOR SHARE OF k,u,cfg,ag,a,root,p")
            .bind(id).bind(root.lease.account.get()).fetch_optional(&mut *tx).await?.ok_or(Error::Denied)?;
        slots::lock(&mut tx, root.user.get(), &[root.lease.account.get()], true).await?;
        runs::adjust_hold(
            &mut tx,
            lease.call,
            &root.quote.customer_rate(),
            units,
            ::ledger::HoldChange::Extend,
        )
        .await?;
        // Re-read after the policy roots and original windows have been
        // locked. A price break can make the money delta zero even though
        // another segment needs fresh authorization. Never move old usage.
        let valid: bool = sqlx::query_scalar(
            "WITH original AS (
                SELECT w.* FROM hold_lines l JOIN quota_windows w ON w.id=l.window_id
                WHERE l.hold_id=$1
             ), decision AS MATERIALIZED (SELECT clock_timestamp() AS at)
             SELECT $2>at
               AND NOT EXISTS (SELECT FROM original WHERE starts_at>at OR ends_at<=at)
               AND NOT EXISTS (
                SELECT FROM hard_limits h
                WHERE ((h.scope_kind='invocation' AND h.scope_id=$3)
                    OR (h.scope_kind='account' AND h.scope_id=$4)
                    OR (h.scope_kind='platform' AND h.scope_id=$5))
                  AND NOT EXISTS (SELECT FROM original w WHERE w.generation=h.id
                     AND w.scope_kind=h.scope_kind AND w.scope_id=h.scope_id AND w.dimension=h.dimension))
             FROM decision")
            .bind(id).bind(valid_until).bind(grant).bind(root.lease.account.get()).bind(platform)
            .fetch_one(&mut *tx).await?;
        if !valid {
            return Err(Error::Stale);
        }
        if let Some(used) = confirmed {
            let meter = root.quote.meter;
            meter
                .validate(&gateway::meter::usage(used))
                .map_err(|_| Error::Invalid)?;
            let input = used.input.ok_or(Error::Invalid)?;
            if used.total == 0
                || input > used.total
                || used.total >= units
                || used.cached_input.is_some_and(|n| n > input)
            {
                return Err(Error::Invalid);
            }
            // The requested bound identifies a pull, even if a tier break
            // made its money delta zero. Evidence 1 is the final meter.
            let bound = i64::from(units);
            let total = i64::from(used.total);
            let tier = used.tier.map(ServiceTier::as_str);
            let cached = used.cached_input.map(i64::from);
            let last = sqlx::query_as::<_, (i64, i64, Option<i64>, Option<String>, Option<i64>)>(
                "SELECT evidence_no,units,input_units,service_tier,cached_input FROM observations
                 WHERE attempt_id=$1 AND dimension=$2 AND source='checkpoint'
                 ORDER BY evidence_no DESC LIMIT 1",
            )
            .bind(root.attempt)
            .bind(meter.evidence())
            .fetch_optional(&mut *tx)
            .await?;
            let replay = last.as_ref().is_some_and(|row| row.0 == bound);
            if let Some((previous, prior, prior_input, prior_tier, prior_cached)) = last {
                let valid = if replay {
                    total == prior
                } else {
                    bound > previous && total > prior && total <= previous
                };
                if !valid
                    || prior_cached != cached
                    || prior_tier.as_deref() != tier
                    || prior_input != Some(i64::from(input))
                {
                    return Err(Error::Conflict);
                }
            }
            if !replay {
                sqlx::query(
                    "INSERT INTO observations(attempt_id,dimension,evidence_no,units,source,input_units,service_tier,cached_input)
                     VALUES($1,$2,$3,$4,'checkpoint',$5,$6,$7)",
                )
                .bind(root.attempt)
                .bind(meter.evidence())
                .bind(bound)
                .bind(total)
                .bind(i64::from(input))
                .bind(tier)
                .bind(cached)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await.map_err(|_| Error::CommitUnknown)
    }
}

#[derive(Clone)]
pub struct PgSettlement {
    pub(super) settlement: PgPool,
}

impl PgSettlement {
    /// Settle the call and persist optional history or native object changes
    /// in the same transaction as the billing transition.
    pub async fn finish_native(
        &self,
        cmd: Finish,
        history: Option<&[u8]>,
        object: Option<&provider_objects::Change>,
    ) -> Result<()> {
        let mut tx = self.settlement.begin().await?;
        let root = Root::lock(&mut tx, cmd.lease.call.get()).await?;
        let transition = apply(&mut tx, &root, cmd, FinishSource::Attempt).await?;
        if let Some(change) = object
            && transition == Some(CallState::Settled)
        {
            change.apply(&mut tx, cmd.lease).await?;
        }
        if let Some(sealed) = history
            && transition == Some(CallState::Settled)
        {
            sqlx::query("INSERT INTO conversation_history(call_id,sealed) VALUES($1,$2)")
                .bind(cmd.lease.call.get())
                .bind(sealed)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await.map_err(|_| Error::CommitUnknown)
    }

    pub async fn delivered(&self, lease: Lease) -> Result<()> {
        sqlx::query("UPDATE calls SET ended=true WHERE id=$1 AND generation=$2 AND state='settled' AND output_attempt IS NOT NULL")
            .bind(lease.call.get()).bind(lease.generation).execute(&self.settlement).await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgReview {
    pub(super) ordinary: PgPool,
}

impl PgReview {
    pub async fn resolve(
        &self,
        cmd: Command,
        actor_revision: i64,
        mut proof: Proof,
        evidence: String,
    ) -> Result<Option<i64>> {
        let mut w = super::command::begin_admin(&self.ordinary, cmd, actor_revision).await?;
        // Check replays as well as new decisions. begin_admin holds the actor
        // revision and checks the write action until commit.
        sqlx::query("SELECT 1 WHERE review_in_scope($1,$2,$3)")
            .bind(w.command.actor)
            .bind(actor_revision)
            .bind(w.id)
            .fetch_one(&mut *w.tx)
            .await?;
        let mut released = None;
        if w.fresh {
            let root = Root::lock(&mut w.tx, w.id).await?;
            if root.state == CallState::Review
                && let Proof::Complete(ref mut units) = proof
            {
                let (confirmed, input, tier, cached) = sqlx::query_as::<_,(Option<i64>, Option<i64>, Option<String>, Option<i64>)>(
                    "SELECT confirmed_units,confirmed_input,confirmed_tier,confirmed_cached_input FROM review_details WHERE call_id=$1",
                )
                .bind(w.id)
                .fetch_one(&mut *w.tx)
                .await?;
                // Only the original attempt can attest discounts.
                units.cached_input = cached
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|_| Error::Invalid)?;
                units.tier = tier
                    .map(|value| value.parse().map_err(|_| Error::Invalid))
                    .transpose()?;
                if let Some(n) = input {
                    let n = u32::try_from(n).map_err(|_| Error::Invalid)?;
                    if units.input.is_some_and(|given| given != n) {
                        return Err(Error::Conflict);
                    }
                    units.input = Some(n);
                }
                if confirmed.is_some_and(|n| i64::from(units.total) < n)
                    || (root.quote.rate.output_unit.is_some() && units.input.is_none())
                {
                    return Err(Error::Conflict);
                }
            }
            let cmd = Finish {
                lease: root.lease,
                proof,
                cause: "verified",
            };
            let decision = apply(&mut w.tx, &root, cmd, FinishSource::Manual)
                .await?
                .ok_or(Error::Conflict)?;
            released = Some(root.lease.account.get());
            sqlx::query("UPDATE reviews SET reviewer=$2,evidence=$3,decision=$4,resolved_at=now() WHERE call_id=$1 AND resolved_at IS NULL RETURNING call_id")
                .bind(w.id).bind(w.command.actor).bind(evidence).bind(decision.as_str()).fetch_one(&mut *w.tx).await?;
            sqlx::query("DELETE FROM work WHERE action_kind='review' AND business_id=$1")
                .bind(w.id)
                .execute(&mut *w.tx)
                .await?;
        }
        w.commit().await?;
        Ok(released)
    }
}

#[derive(Clone)]
pub struct PgRecovery {
    pub(super) recovery: PgPool,
}

impl PgRecovery {
    /// Recheck after taking the root lock. Expiry never proves non-acceptance.
    pub async fn recover(&self, id: i64) -> Result<()> {
        let mut tx = self.recovery.begin().await?;
        let root = Root::lock(&mut tx, id).await?;
        if root.quote.meter == MeterSpec::IMAGES && root.state == CallState::Running {
            jobs::complete(&mut tx, &root).await?;
        } else if root.quote.meter == MeterSpec::IMAGES && root.state == CallState::Settled {
            sqlx::query(
                "UPDATE image_jobs SET state='deleted',output=NULL
                WHERE call_id=$1 AND state='completed' AND retain_until<=clock_timestamp()",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
        } else if root.state == CallState::Review {
            let due: bool = sqlx::query_scalar(
                "SELECT active AND release_by<=clock_timestamp() FROM holds WHERE id=$1",
            )
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            if due {
                root.finalize_funds(&mut tx, None).await?;
                sqlx::query(
                    "INSERT INTO notices(owner_id,call_id,kind) VALUES($1,$2,'hold_expired')",
                )
                .bind(root.user.get())
                .bind(id)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE work SET status='review' WHERE action_kind='review' AND business_id=$1",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
            }
        } else if root.expired
            && let Some(proof) = root.state.expiry_proof()
        {
            apply(
                &mut tx,
                &root,
                Finish {
                    lease: root.lease,
                    proof,
                    cause: "lease_expired",
                },
                FinishSource::Attempt,
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
