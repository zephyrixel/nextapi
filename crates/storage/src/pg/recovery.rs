use super::{
    finish::{Root, apply},
    *,
};
use ::ledger::MeterSpec;
use gateway::{
    CallState, FinishSource,
    chat::{Finish, Proof},
};
use sqlx::postgres::PgListener;
use std::time::Duration;

impl PgRecovery {
    /// Subscribe before taking the initial snapshot, then sleep until the
    /// earliest known outstanding deadline or a newly committed intent.
    pub async fn supervise(&self) -> Result<()> {
        let mut failures = 0;
        loop {
            match self.watch_deadlines(&mut failures).await {
                Err(Error::Unavailable | Error::CommitUnknown) if failures < 5 => {
                    // The listener and its deadline snapshot must be replaced
                    // together. Re-read durable facts after an uncertain commit.
                    tokio::time::sleep(Duration::from_millis(250 << failures)).await;
                    failures += 1;
                }
                result => return result,
            }
        }
    }

    async fn watch_deadlines(&self, failures: &mut u32) -> Result<()> {
        let mut listener = PgListener::connect_with(&self.recovery).await?;
        listener.listen("nextapi_due").await?;
        loop {
            let due:Option<(i64,Time,bool)>=sqlx::query_as("SELECT id,due,false FROM (
                SELECT id,expires_at due FROM calls WHERE state IN ('running','waiting')
                UNION ALL SELECT call_id,expires_at FROM image_jobs WHERE state='queued'
                UNION ALL SELECT call_id,retain_until FROM image_jobs WHERE state='completed'
                UNION ALL SELECT h.id,h.release_by FROM holds h JOIN reviews r ON r.call_id=h.id WHERE h.active
              ) AS pending
              UNION ALL
              SELECT w.business_id,coalesce(s.observed_at,w.available_at),true
                FROM work w LEFT JOIN refund_results s ON s.action_id=w.business_id
                WHERE w.action_kind='refund' AND (w.status='uncertain' OR s.action_id IS NOT NULL)
              ORDER BY due,id LIMIT 1")
                .fetch_optional(&self.recovery).await?;
            let Some((id, deadline, refund)) = due else {
                // recv() would hide a reconnect and wait past jobs whose
                // notification was lost while the connection was down.
                listener.try_recv().await?;
                *failures = 0;
                continue;
            };
            let mut next = deadline.timestamp_millis();
            loop {
                let delay = (next - chrono::Utc::now().timestamp_millis()).max(0) as u64;
                tokio::select! {
                    _=tokio::time::sleep(Duration::from_millis(delay))=>break,
                    msg=listener.try_recv()=>{
                        let Some(msg)=msg? else{break};
                        if let Ok(at)=msg.payload().parse::<i64>() {next=next.min(at)}
                    }
                }
            }
            if deadline <= chrono::Utc::now() {
                if refund {
                    self.recover_refund(id).await?
                } else {
                    self.recover(id).await?
                }
            }
            *failures = 0;
        }
    }

    pub async fn pending(&self) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM calls WHERE state IN ('running','waiting','review')",
        )
        .fetch_one(&self.recovery)
        .await?)
    }
}

#[derive(Clone)]
pub struct PgReview {
    pub(super) ordinary: PgPool,
}

impl application::usage::Resolve for PgReview {
    async fn resolve(
        &self,
        actor: &access::Actor,
        meta: WriteMeta,
        call: i64,
        mut proof: Proof,
        evidence: String,
    ) -> std::result::Result<Option<i64>, application::write::Failure> {
        let cmd = Command::by(meta, actor, "review", Some(call));
        let mut w = super::command::begin_admin(&self.ordinary, cmd).await?;
        // Check replays as well as new decisions. begin_admin holds the actor
        // revision and checks the write action until commit.
        sqlx::query("SELECT 1 WHERE review_in_scope($1,$2,$3)")
            .bind(w.command.actor)
            .bind(w.command.revision)
            .bind(w.id)
            .fetch_one(&mut *w.tx)
            .await
            .map_err(Error::from)?;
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
                .fetch_one(&mut *w.tx).await.map_err(Error::from)?;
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
                        return Err(Error::Conflict.into());
                    }
                    units.input = Some(n);
                }
                if confirmed.is_some_and(|n| i64::from(units.total) < n)
                    || (root.needs_input_units() && units.input.is_none())
                {
                    return Err(Error::Conflict.into());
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
            if root.meter() == MeterSpec::IMAGES {
                sqlx::query(
                    "UPDATE image_jobs SET state='failed' WHERE call_id=$1 AND state='review'",
                )
                .bind(w.id)
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            }
            released = Some(root.lease.account.get());
            sqlx::query("UPDATE reviews SET reviewer=$2,evidence=$3,decision=$4,resolved_at=now() WHERE call_id=$1 AND resolved_at IS NULL RETURNING call_id")
                .bind(w.id).bind(w.command.actor).bind(evidence).bind(decision.as_str()).fetch_one(&mut *w.tx).await.map_err(Error::from)?;
            sqlx::query("DELETE FROM work WHERE action_kind='review' AND business_id=$1")
                .bind(w.id)
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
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
        if root.meter() == MeterSpec::IMAGES && root.state == CallState::Running {
            if let Some(cmd) = jobs::expire(&mut tx, root.lease).await? {
                apply(&mut tx, &root, cmd, FinishSource::Attempt).await?;
            }
        } else if root.meter() == MeterSpec::IMAGES && root.state == CallState::Settled {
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
