use super::*;
use commerce::{
    Approval, ProcessRefund, RefundApplication, RefundDispatch, RefundWriter, Resolution,
};
use core_types::RefundId;

#[derive(Clone)]
pub struct PgRefunds {
    pub(super) ordinary: PgPool,
    pub(super) callback: PgPool,
    pub(super) recovery: PgPool,
}

impl application::checkout::RefundRequests for PgRefunds {
    async fn pending_refunds(
        &self,
        actor: &access::Actor,
        order: i64,
    ) -> std::result::Result<Vec<commerce::refund::Pending>, application::write::Failure> {
        Ok(sqlx::query_as::<_, (i64, i64, String)>(
            "SELECT r.id,r.minor_units,r.reason FROM refunds r
            JOIN orders o ON o.id=r.order_id
            WHERE o.id=$1 AND o.paid_at IS NOT NULL AND r.action_id IS NULL
            AND r.declined_at IS NULL AND r.settlement_id IS NULL
            AND o.instance_id IN (SELECT visible_order_instances($2,$3)) ORDER BY r.id",
        )
        .bind(order)
        .bind(actor.id)
        .bind(actor.revision)
        .fetch_all(&self.ordinary)
        .await
        .map_err(Error::from)?
        .into_iter()
        .map(|(id, minor, reason)| commerce::refund::Pending { id, minor, reason })
        .collect())
    }

    async fn request(
        &self,
        actor: &access::Actor,
        meta: application::write::WriteMeta,
        request: RefundApplication,
    ) -> std::result::Result<RefundId, application::write::Failure> {
        let cmd = Command::by(meta, actor, "refund_request", None);
        let RefundApplication {
            order,
            minor,
            reason,
        } = request;
        let order = order.get();
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if w.fresh {
            let total: i64 = sqlx::query_scalar(
                "SELECT minor_units FROM orders
                WHERE id=$1 AND owner_id=$2 AND paid_at IS NOT NULL FOR UPDATE",
            )
            .bind(order)
            .bind(w.command.actor)
            .fetch_one(&mut *w.tx)
            .await
            .map_err(Error::from)?;
            let claimed: i64 = sqlx::query_scalar(
                "SELECT coalesce(sum(minor_units),0)::bigint FROM refunds WHERE order_id=$1 AND declined_at IS NULL",
            )
            .bind(order)
            .fetch_one(&mut *w.tx).await.map_err(Error::from)?;
            let quote: Option<i64> =
                sqlx::query_scalar("SELECT minor FROM external_checkouts WHERE order_id=$1")
                    .bind(order)
                    .fetch_optional(&mut *w.tx)
                    .await
                    .map_err(Error::from)?;
            ProcessRefund::amount(total, claimed, minor, quote).map_err(Error::from)?;
            sqlx::query("INSERT INTO refunds(id,order_id,minor_units,reason) VALUES($1,$2,$3,$4)")
                .bind(w.id)
                .bind(order)
                .bind(minor)
                .bind(reason)
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
        }
        Ok(w.commit_intent(&self.ordinary)
            .await?
            .0
            .try_into()
            .map_err(Error::from)?)
    }
}

impl PgRefunds {
    /// Reserve the principal before handing the action to the isolated rail.
    /// Replaying the approval returns its action id, even after resolution.
    pub async fn approve(
        &self,
        actor: &access::Actor,
        meta: application::write::WriteMeta,
        approval: Approval,
    ) -> Result<(RefundId, bool)> {
        let cmd = Command::by(meta, actor, "approve_refund", None);
        let order = approval.order.get();
        let request = approval.request.get();
        let reason = approval.reason;
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        let user: i64 = sqlx::query_scalar(
            "SELECT o.owner_id FROM orders o JOIN receipts r ON o.id=r.order_id AND o.instance_id=r.instance_id
             WHERE o.id=$1 AND o.paid_at IS NOT NULL
             AND o.instance_id IN (SELECT visible_order_instances($2,$3)) FOR UPDATE OF o",
        )
        .bind(order)
        .bind(w.command.actor)
        .bind(w.command.revision)
        .fetch_one(&mut *w.tx)
        .await?;
        if w.fresh {
            let minor: i64 = sqlx::query_scalar(
                "UPDATE refunds SET action_id=$3,approver_id=$4,approval_reason=$5
                 WHERE order_id=$1 AND id=$2 AND action_id IS NULL AND settlement_id IS NULL AND declined_at IS NULL
                 RETURNING minor_units",
            )
            .bind(order)
            .bind(request)
            .bind(w.id)
            .bind(w.command.actor)
            .bind(reason)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Conflict)?;
            // Already consumed funds require a manual adjustment. An
            // approval cannot seize a live call's reservation.
            let hold = ::ledger::charge::usd_minor(minor).map_err(|_| Error::Invalid)?;
            sqlx::query(
                "UPDATE wallets SET held=held+$2::numeric
                 WHERE owner_id=$1 AND booked-held>=$2::numeric RETURNING owner_id",
            )
            .bind(user)
            .bind(numeric(&hold))
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Conflict)?;
            sqlx::query(
                "INSERT INTO work(action_kind,business_id,step,available_at,status)
                VALUES('refund',$1,1,clock_timestamp()+interval '15 minutes','uncertain')",
            )
            .bind(w.id)
            .execute(&mut *w.tx)
            .await?;
            sqlx::query(
                "INSERT INTO simulated_refund_results(action_id,returned)
                SELECT $1,true WHERE NOT EXISTS(SELECT FROM external_checkouts WHERE order_id=$2)",
            )
            .bind(w.id)
            .bind(order)
            .execute(&mut *w.tx)
            .await?;
        }
        let (id, fresh) = w.commit_intent(&self.ordinary).await?;
        Ok((id.try_into()?, fresh))
    }
}

impl RefundWriter for PgRefunds {
    type Error = Error;

    // Persist the first dispatch before sending. All later workers may only query.
    async fn claim(&self, action: RefundId) -> Result<Option<RefundDispatch>> {
        let action = action.get();
        let mut tx = self.ordinary.begin().await?;
        let pending:Option<(i64,i64,i64,bool)>=sqlx::query_as("SELECT r.order_id,
            r.minor_units,o.minor_units,r.dispatched_at IS NULL
            FROM refunds r JOIN external_checkouts e ON e.order_id=r.order_id JOIN orders o ON o.id=r.order_id
            WHERE r.action_id=$1 AND r.settlement_id IS NULL AND r.declined_at IS NULL AND NOT EXISTS(
                SELECT FROM external_refund_results WHERE action_id=$1) FOR UPDATE OF r")
            .bind(action).fetch_optional(&mut *tx).await?;
        let Some((order, minor, total, send)) = pending else {
            return Ok(None);
        };
        let checkout: checkout::Checkout =
            sqlx::query_as("SELECT * FROM external_checkouts WHERE order_id=$1")
                .bind(order)
                .fetch_one(&mut *tx)
                .await?;
        sqlx::query("UPDATE refunds SET dispatched_at=clock_timestamp() WHERE action_id=$1")
            .bind(action)
            .execute(&mut *tx)
            .await?;
        let mut job = RefundDispatch {
            amount: ProcessRefund::amount(total, 0, minor, Some(checkout.quote.minor))?,
            transaction: checkout.transaction_ref.ok_or(Error::Denied)?,
            charge: commerce::Charge {
                order: order.try_into()?,
                quote: checkout.quote,
                remote: checkout.remote,
            },
            send,
        };
        if tx.commit().await.is_err() {
            let dispatched: bool = sqlx::query_scalar(
                "SELECT dispatched_at IS NOT NULL FROM refunds WHERE action_id=$1",
            )
            .bind(action)
            .fetch_one(&self.ordinary)
            .await?;
            if !dispatched {
                return Err(Error::CommitUnknown);
            }
            job.send = false;
        }
        Ok(Some(job))
    }

    async fn record(&self, action: RefundId, returned: bool) -> Result<()> {
        sqlx::query(
            "INSERT INTO external_refund_results(action_id,returned)
            SELECT r.action_id,$2 FROM refunds r JOIN external_checkouts e USING(order_id)
            WHERE action_id=$1 AND dispatched_at IS NOT NULL ON CONFLICT DO NOTHING",
        )
        .bind(action.get())
        .bind(returned)
        .execute(&self.callback)
        .await?;
        Ok(())
    }

    async fn recover(&self, action: RefundId) -> Result<()> {
        recover_refund(&self.recovery, action.get()).await
    }
}

impl PgRefunds {
    pub async fn pending_external_refunds(&self) -> Result<Vec<RefundId>> {
        sqlx::query_scalar::<_, i64>(
            "SELECT r.action_id FROM refunds r JOIN external_checkouts e USING(order_id)
            WHERE action_id IS NOT NULL AND settlement_id IS NULL AND declined_at IS NULL
            AND (dispatched_at IS NULL OR dispatched_at<now()-interval '2 minutes')
            AND NOT EXISTS(SELECT FROM external_refund_results x WHERE x.action_id=r.action_id)
            ORDER BY dispatched_at NULLS FIRST LIMIT 16",
        )
        .fetch_all(&self.recovery)
        .await?
        .into_iter()
        .map(|id| Ok(id.try_into()?))
        .collect()
    }
}

impl PgRecovery {
    pub(super) async fn recover_refund(&self, action: i64) -> Result<()> {
        recover_refund(&self.recovery, action).await
    }
}

/// Both replicas can observe the same result. Serialize on the order, then
/// read the outstanding request in a new snapshot.
pub(super) async fn recover_refund(pool: &PgPool, action: i64) -> Result<()> {
    let mut tx = pool.begin().await?;
    let user: i64 = sqlx::query_scalar(
        "SELECT owner_id FROM orders
            WHERE id=(SELECT order_id FROM refunds WHERE action_id=$1) FOR UPDATE",
    )
    .bind(action)
    .fetch_one(&mut *tx)
    .await?;
    let pending:Option<(i64,i64,Option<bool>)>=sqlx::query_as(
            "SELECT r.id,r.minor_units,s.returned FROM refunds r
             LEFT JOIN refund_results s USING(action_id)
             WHERE r.action_id=$1 AND r.settlement_id IS NULL AND r.declined_at IS NULL FOR UPDATE OF r")
            .bind(action).fetch_optional(&mut *tx).await?;
    let Some((request, minor, returned)) = pending else {
        return Ok(());
    };
    let plan = ProcessRefund::resolve(minor, returned)?;
    if matches!(plan, Resolution::Review) {
        sqlx::query(
            "UPDATE work SET status='review' WHERE action_kind='refund'
                AND business_id=$1 AND status='uncertain' AND available_at<=clock_timestamp()",
        )
        .bind(action)
        .execute(&mut *tx)
        .await?;
        return tx.commit().await.map_err(|_| Error::CommitUnknown);
    }
    let hold = ::ledger::charge::usd_minor(minor).map_err(|_| Error::Invalid)?;
    sqlx::query("UPDATE wallets SET held=held-$2::numeric WHERE owner_id=$1")
        .bind(user)
        .bind(numeric(&hold))
        .execute(&mut *tx)
        .await?;
    let kind = if let Resolution::Reverse(change) = plan {
        let settlement =
            ledger::post(&mut tx, user, "refund", request, "principal", &change).await?;
        affiliates::reverse(&mut tx, request, minor).await?;
        sqlx::query("UPDATE refunds SET approved_at=now(),settlement_id=$2 WHERE id=$1")
            .bind(request)
            .bind(settlement)
            .execute(&mut *tx)
            .await?;
        "refunded"
    } else {
        sqlx::query("UPDATE refunds SET declined_at=now() WHERE id=$1")
            .bind(request)
            .execute(&mut *tx)
            .await?;
        "refund_declined"
    };
    sqlx::query("DELETE FROM work WHERE action_kind='refund' AND business_id=$1")
        .bind(action)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO outbox(source,kind) VALUES($1,$2)")
        .bind(action)
        .bind(kind)
        .execute(&mut *tx)
        .await?;
    if tx.commit().await.is_err() {
        let recorded: bool = sqlx::query_scalar(
            "SELECT CASE WHEN $2 THEN settlement_id IS NOT NULL ELSE declined_at IS NOT NULL END
             FROM refunds WHERE action_id=$1",
        )
        .bind(action)
        .bind(returned)
        .fetch_one(pool)
        .await?;
        if !recorded {
            return Err(Error::CommitUnknown);
        }
    }
    Ok(())
}
