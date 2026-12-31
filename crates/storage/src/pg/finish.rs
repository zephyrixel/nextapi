use super::*;

use core_types::{AccountId, Amount, CallId};
use gateway::chat::{Finish, Lease, Proof, ServiceTier, Usage};

#[derive(sqlx::FromRow)]
struct RootRow {
    usage_only: bool,
    dimension: String,
    user_id: i64,
    subscription_id: Option<i64>,
    state: String,
    generation: i64,
    attempt: i64,
    account_id: i64,
    #[sqlx(flatten)]
    rate: catalog::RateRow,
    multiplier: String,
    units: Option<i64>,
    bound: bool,
    expired: bool,
}

pub(super) struct Root {
    usage_only: bool,
    dimension: String,
    user_id: i64,
    subscription_id: Option<i64>,
    state: String,
    generation: i64,
    attempt: i64,
    account_id: i64,
    rate: ::ledger::Rate,
    multiplier: String,
    units: Option<i64>,
    bound: bool,
    expired: bool,
}

impl Root {
    fn evidence_dimension(&self) -> &str {
        if self.dimension == "total_tokens" {
            "tokens"
        } else {
            &self.dimension
        }
    }
    pub(super) async fn lock(tx: &mut Tx<'_>, call: i64) -> Result<Self> {
        let row: RootRow = sqlx::query_as("SELECT q.usage_only,c.dimension,q.subscription_id,c.user_id,c.state,c.generation,a.id attempt,a.account_id,p.unit_price::text unit,p.output_unit_price::text output_unit,p.cached_input_unit_price::text cached_unit,p.flex_multiplier::text flex_multiplier,p.denominator,array_append(p.factors,q.price_factor::text) factors,p.steps,
            a.multiplier::text multiplier,c.units,
            c.output_attempt IS NOT NULL bound,c.expires_at<=clock_timestamp() expired
            FROM calls c JOIN attempts a ON a.call_id=c.id AND a.ordinal=c.generation
            JOIN quotes q ON q.id=c.id JOIN prices p ON p.id=q.price_id WHERE c.id=$1 FOR UPDATE OF c")
            .bind(call)
            .fetch_one(&mut **tx)
            .await?;
        Ok(Self {
            usage_only: row.usage_only,
            dimension: row.dimension,
            user_id: row.user_id,
            subscription_id: row.subscription_id,
            state: row.state,
            generation: row.generation,
            attempt: row.attempt,
            account_id: row.account_id,
            rate: row.rate.into(),
            multiplier: row.multiplier,
            units: row.units,
            bound: row.bound,
            expired: row.expired,
        })
    }
    pub(super) fn lease(&self, id: i64) -> Result<Lease> {
        Ok(Lease {
            call: CallId::try_from(id)?,
            generation: self.generation,
            account: AccountId::try_from(self.account_id)?,
        })
    }
}

async fn unhold(
    tx: &mut Tx<'_>,
    id: i64,
    user: i64,
    charge: Option<&sqlx::types::BigDecimal>,
) -> Result<()> {
    sqlx::query("SELECT finalize_funds($1,$2,$3)")
        .bind(id)
        .bind(user)
        .bind(charge)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(super) async fn apply(tx: &mut Tx<'_>, root: &Root, cmd: Finish, review: bool) -> Result<()> {
    let id = cmd.lease.call.get();
    if root.lease(id)? != cmd.lease {
        return Err(Error::Stale);
    }
    let released = matches!(cmd.proof, Proof::NotSent | Proof::Rejected);
    match root.state.as_str() {
        "settled" => {
            let Proof::Complete(usage) = cmd.proof else {
                return Err(Error::Conflict);
            };
            // FOR UPDATE can return the winner's updated call while a
            // subquery in that statement still sees pre-commit evidence.
            let (input,tier,cached,written): (Option<i64>,Option<String>,Option<i64>,Option<i64>) = sqlx::query_as(
                "SELECT input_units,service_tier,cached_input,cache_written FROM observations WHERE attempt_id=$1 AND evidence_no=1 AND dimension=$2",
            )
            .bind(root.attempt)
            .bind(root.evidence_dimension())
            .fetch_one(&mut **tx).await?;
            if Some(i64::from(usage.total)) != root.units
                || usage.input.map(i64::from) != input
                || usage.cached_input.map(i64::from) != cached
                || usage.cache_written.map(i64::from) != written
                || usage.tier.map(ServiceTier::as_str) != tier.as_deref()
            {
                return Err(Error::Conflict);
            }
            return Ok(());
        }
        "released" if released => return Ok(()),
        "review" if cmd.proof == Proof::Unknown => return Ok(()),
        "review" if review => {}
        "waiting" if released => {}
        "running" if !review => {}
        _ => return Err(Error::Conflict),
    }
    if review && root.dimension == "images" {
        sqlx::query("UPDATE image_jobs SET state='failed' WHERE call_id=$1 AND state='review'")
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    if root.bound && released {
        return Err(Error::Conflict);
    }
    if root.dimension == "cache_storage" {
        if released {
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
    let mut units = None;
    let mut input = None;
    let mut tier = None;
    let mut cached_input = None;
    let mut written = None;

    let (state, acceptance) = match cmd.proof {
        Proof::Complete(n) => {
            if (n.input.is_some()
                || n.tier.is_some()
                || n.cached_input.is_some()
                || n.cache_written.is_some())
                && root.dimension != "total_tokens"
                || root.dimension == "search_success" && n.total != 1
            {
                return Err(Error::Invalid);
            }
            let amount = root
                .rate
                .charge(super::usage(n))
                .map_err(|_| Error::Invalid)?;
            unhold(tx, id, root.user_id, Some(&numeric(&amount))).await?;
            if root.subscription_id.is_none() && !root.usage_only {
                let debit = Amount::from_atoms(amount.currency().clone(), -amount.atoms())
                    .map_err(|_| Error::Invalid)?;
                ledger::post(tx, root.user_id, "call", id, "usage", &debit).await?;
            }
            let mut cost_rate = root.rate.clone();
            cost_rate.factors.pop(); // Account costs exclude the member price override.
            cost_rate.factors.push(root.multiplier.clone());
            spent = Some(numeric(
                &cost_rate
                    .charge(super::usage(n))
                    .map_err(|_| Error::Invalid)?,
            ));
            billed = Some(if root.usage_only {
                0.into()
            } else {
                numeric(&amount)
            });
            units = Some(i64::from(n.total));
            input = n.input.map(i64::from);
            cached_input = n.cached_input.map(i64::from);
            written = n.cache_written.map(i64::from);
            tier = n.tier.map(ServiceTier::as_str);
            ("settled", "accepted")
        }
        Proof::NotSent | Proof::Rejected => {
            unhold(tx, id, root.user_id, None).await?;
            spent = Some(0.into());
            ("released", "rejected")
        }
        Proof::Unknown => {
            sqlx::query("INSERT INTO reviews(call_id,reason) VALUES($1,$2)")
                .bind(id)
                .bind(cmd.cause)
                .execute(&mut **tx)
                .await?;
            sqlx::query("INSERT INTO work(action_kind,business_id,step,available_at) SELECT 'review',id,1,release_by FROM holds WHERE id=$1")
                .bind(id).execute(&mut **tx).await?;
            ("review", "unknown")
        }
    };
    // For JSON the complete response is still private. Bind its one source
    // atomically with C. Streams have already bound before their first byte.
    // A segment can commit while C is waiting for the call lock. Check the
    // bound attempt again in this statement's fresh snapshot, including
    // provider completions. A mismatch rolls back the entire settlement.
    sqlx::query("WITH attempt AS (
        UPDATE attempts SET acceptance=$2,cost=$3,cause=$4,finished_at=coalesce(finished_at,clock_timestamp())
        WHERE id=$1 AND ($5::bigint IS NULL OR NOT $14 OR NOT EXISTS (
            SELECT FROM observations WHERE attempt_id=$1 AND dimension='tokens' AND source='checkpoint'
              AND (units>$5 OR service_tier IS DISTINCT FROM $15::text
                OR cached_input IS DISTINCT FROM $16::bigint OR (input_units IS NOT NULL AND input_units IS DISTINCT FROM $13::bigint))
        )) RETURNING id,call_id
    ), evidence AS (
        INSERT INTO observations(attempt_id,dimension,evidence_no,units,source,input_units,service_tier,cached_input,cache_written) SELECT id,$10,1,$5,$6,$13,$15,$16,$17 FROM attempt WHERE $5::bigint IS NOT NULL
    ), done AS (
        UPDATE calls c SET state=$7,units=$5,amount=$8,
            output_attempt=CASE WHEN $5 IS NOT NULL AND NOT $9 AND $10<>'images' THEN a.id ELSE c.output_attempt END
        FROM attempt a WHERE c.id=a.call_id
        RETURNING c.id,c.generation,c.amount
    ), freed AS (
        DELETE FROM slot s USING done d WHERE s.holder=d.id AND s.generation=d.generation
          AND (s.kind='user' OR s.resource_id=capacity_owner($11)) AND ($7<>'review' OR NOT s.hold_until_confirmed)
    ), subscription AS (
        INSERT INTO settlements(business_kind,business_id,fee_kind,amount)
        SELECT 'call',id,'subscription',-amount FROM done WHERE $12 AND amount IS NOT NULL
    ) INSERT INTO outbox(source,kind) SELECT id,$7 FROM done RETURNING id")
        .bind(root.attempt).bind(acceptance).bind(spent).bind(cmd.cause).bind(units)
        .bind(if review { "review" } else { "provider" }).bind(state).bind(billed).bind(review).bind(root.evidence_dimension())
        .bind(root.account_id).bind(root.subscription_id.is_some()).bind(input).bind(root.bound).bind(tier).bind(cached_input).bind(written)
        .fetch_optional(&mut **tx).await?.ok_or(Error::Conflict)?;
    Ok(())
}

impl PgStore {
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
        if root.lease(id)? != lease || root.expired || root.state != "running" {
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
            .bind(id).bind(root.account_id).fetch_optional(&mut *tx).await?.ok_or(Error::Denied)?;
        slots::lock(&mut tx, root.user_id, &[root.account_id], true).await?;
        let target = root.rate.maximum(units).map_err(|_| Error::Invalid)?;
        let ok: bool = sqlx::query_scalar("SELECT adjust_hold($1,$2,NULL)")
            .bind(id)
            .bind(numeric(&target))
            .fetch_one(&mut *tx)
            .await?;
        if !ok {
            return Err(Error::Denied);
        }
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
            .bind(id).bind(valid_until).bind(grant).bind(root.account_id).bind(platform)
            .fetch_one(&mut *tx).await?;
        if !valid {
            return Err(Error::Stale);
        }
        if let Some(used) = confirmed {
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
                 WHERE attempt_id=$1 AND dimension='tokens' AND source='checkpoint'
                 ORDER BY evidence_no DESC LIMIT 1",
            )
            .bind(root.attempt)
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
                     VALUES($1,'tokens',$2,$3,'checkpoint',$4,$5,$6)",
                )
                .bind(root.attempt)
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

    pub async fn finish(&self, cmd: Finish) -> Result<()> {
        self.finish_history(cmd, None).await
    }

    pub async fn finish_history(&self, cmd: Finish, history: Option<&[u8]>) -> Result<()> {
        self.finish_native(cmd, history, None).await
    }

    pub async fn finish_native(
        &self,
        cmd: Finish,
        history: Option<&[u8]>,
        object: Option<&provider_objects::Change>,
    ) -> Result<()> {
        let mut tx = self.settlement.begin().await?;
        let root = Root::lock(&mut tx, cmd.lease.call.get()).await?;
        apply(&mut tx, &root, cmd, false).await?;
        if let Some(change) = object
            && root.state == "running"
            && matches!(cmd.proof, Proof::Complete(_))
        {
            change.apply(&mut tx, cmd.lease).await?;
        }
        if let Some(sealed) = history
            && root.state == "running"
            && matches!(cmd.proof, Proof::Complete(_))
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

    pub async fn resolve(
        &self,
        cmd: Command,
        actor_revision: i64,
        mut proof: Proof,
        evidence: String,
    ) -> Result<Option<i64>> {
        let mut w = self.begin_admin(cmd, actor_revision).await?;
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
            if root.state != "review" || !matches!(proof, Proof::Rejected | Proof::Complete(_)) {
                return Err(Error::Conflict);
            }
            if let Proof::Complete(ref mut units) = proof {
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
                    || (root.rate.output_unit.is_some() && units.input.is_none())
                {
                    return Err(Error::Conflict);
                }
            }
            let cmd = Finish {
                lease: root.lease(w.id)?,
                proof,
                cause: "verified",
            };
            apply(&mut w.tx, &root, cmd, true).await?;
            released = Some(root.account_id);
            sqlx::query("UPDATE reviews SET reviewer=$2,evidence=$3,decision=$4,resolved_at=now() WHERE call_id=$1 AND resolved_at IS NULL RETURNING call_id")
                .bind(w.id).bind(w.command.actor).bind(evidence).bind(if proof==Proof::Rejected{"released"}else{"settled"}).fetch_one(&mut *w.tx).await?;
            sqlx::query("DELETE FROM work WHERE action_kind='review' AND business_id=$1")
                .bind(w.id)
                .execute(&mut *w.tx)
                .await?;
        }
        w.commit().await?;
        Ok(released)
    }

    /// Recheck after taking the root lock. Expiry never proves non-acceptance.
    pub async fn recover(&self, id: i64) -> Result<()> {
        let mut tx = self.recovery.begin().await?;
        let root = Root::lock(&mut tx, id).await?;
        if root.dimension == "images" && root.state == "running" {
            jobs::complete(&mut tx, &root, id).await?;
        } else if root.dimension == "images" && root.state == "settled" {
            sqlx::query(
                "UPDATE image_jobs SET state='deleted',output=NULL
                WHERE call_id=$1 AND state='completed' AND retain_until<=clock_timestamp()",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
        } else if root.state == "review" {
            let due: bool = sqlx::query_scalar(
                "SELECT active AND release_by<=clock_timestamp() FROM holds WHERE id=$1",
            )
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            if due {
                unhold(&mut tx, id, root.user_id, None).await?;
                sqlx::query(
                    "INSERT INTO notices(owner_id,call_id,kind) VALUES($1,$2,'hold_expired')",
                )
                .bind(root.user_id)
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
        } else if root.expired && matches!(root.state.as_str(), "running" | "waiting") {
            let proof = if root.state == "waiting" {
                Proof::Rejected
            } else {
                Proof::Unknown
            };
            apply(
                &mut tx,
                &root,
                Finish {
                    lease: root.lease(id)?,
                    proof,
                    cause: "lease_expired",
                },
                false,
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
