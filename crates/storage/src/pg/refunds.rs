use super::*;
use core_types::{Amount, Currency};

impl PgStore {
    pub async fn pending_refunds(
        &self,
        actor: &identity::Actor,
        order: i64,
    ) -> Result<Vec<(i64, i64, String)>> {
        Ok(sqlx::query_as(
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
        .await?)
    }

    pub async fn request_refund(
        &self,
        cmd: Command,
        order: i64,
        minor: i64,
        reason: String,
    ) -> Result<i64> {
        let mut w = self.begin(cmd).await?;
        if w.fresh {
            let total: i64 = sqlx::query_scalar(
                "SELECT minor_units FROM orders
                WHERE id=$1 AND owner_id=$2 AND paid_at IS NOT NULL FOR UPDATE",
            )
            .bind(order)
            .bind(w.command.actor)
            .fetch_one(&mut *w.tx)
            .await?;
            let claimed: i64 = sqlx::query_scalar(
                "SELECT coalesce(sum(minor_units),0)::bigint FROM refunds WHERE order_id=$1 AND declined_at IS NULL",
            )
            .bind(order)
            .fetch_one(&mut *w.tx)
            .await?;
            let quote: Option<i64> =
                sqlx::query_scalar("SELECT minor FROM external_checkouts WHERE order_id=$1")
                    .bind(order)
                    .fetch_optional(&mut *w.tx)
                    .await?;
            if quote.is_some_and(|q| (i128::from(q) * i128::from(minor)) % i128::from(total) != 0) {
                return Err(Error::Invalid);
            }
            if minor <= 0 || minor > total - claimed {
                return Err(Error::Conflict);
            }
            sqlx::query("INSERT INTO refunds(id,order_id,minor_units,reason) VALUES($1,$2,$3,$4)")
                .bind(w.id)
                .bind(order)
                .bind(minor)
                .bind(reason)
                .execute(&mut *w.tx)
                .await?;
        }
        w.commit().await
    }

    /// Reserve the principal before handing the action to the isolated rail.
    /// Replaying the approval returns its action id, even after resolution.
    pub async fn approve_refund(
        &self,
        cmd: Command,
        actor_revision: i64,
        order: i64,
        request: i64,
        reason: String,
    ) -> Result<i64> {
        let mut w = self.begin_admin(cmd, actor_revision).await?;
        // Replays must still be in scope under the current authority.
        let user: i64 = sqlx::query_scalar(
            "SELECT o.owner_id FROM orders o JOIN receipts r ON o.id=r.order_id AND o.instance_id=r.instance_id
             WHERE o.id=$1 AND o.paid_at IS NOT NULL
             AND o.instance_id IN (SELECT visible_order_instances($2,$3)) FOR UPDATE OF o",
        )
        .bind(order)
        .bind(w.command.actor)
        .bind(actor_revision)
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
            sqlx::query(
                "UPDATE wallets SET held=held+$2::bigint/100::numeric
                WHERE owner_id=$1 AND booked-held>=$2::bigint/100::numeric RETURNING owner_id",
            )
            .bind(user)
            .bind(minor)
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
        w.commit().await
    }

    /// Both replicas can observe the same result. Serialize on the order,
    /// then read the outstanding request in a new snapshot.
    pub(super) async fn recover_refund(&self, action: i64) -> Result<()> {
        let mut tx = self.recovery.begin().await?;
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
        let Some(returned) = returned else {
            sqlx::query(
                "UPDATE work SET status='review' WHERE action_kind='refund'
                AND business_id=$1 AND status='uncertain' AND available_at<=clock_timestamp()",
            )
            .bind(action)
            .execute(&mut *tx)
            .await?;
            return tx.commit().await.map_err(|_| Error::CommitUnknown);
        };
        sqlx::query("UPDATE wallets SET held=held-$2::bigint/100::numeric WHERE owner_id=$1")
            .bind(user)
            .bind(minor)
            .execute(&mut *tx)
            .await?;
        if returned {
            let currency = Currency::parse("USD").map_err(|_| Error::Invalid)?;
            let change = Amount::from_atoms(currency, -i128::from(minor) * 1_000_000)
                .map_err(|_| Error::Invalid)?;
            let settlement =
                ledger::post(&mut tx, user, "refund", request, "principal", &change).await?;
            affiliates::reverse(&mut tx, request, minor).await?;
            sqlx::query("UPDATE refunds SET approved_at=now(),settlement_id=$2 WHERE id=$1")
                .bind(request)
                .bind(settlement)
                .execute(&mut *tx)
                .await?;
        } else {
            sqlx::query("UPDATE refunds SET declined_at=now() WHERE id=$1")
                .bind(request)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("DELETE FROM work WHERE action_kind='refund' AND business_id=$1")
            .bind(action)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO outbox(source,kind) VALUES($1,$2)")
            .bind(action)
            .bind(if returned {
                "refunded"
            } else {
                "refund_declined"
            })
            .execute(&mut *tx)
            .await?;
        tx.commit().await.map_err(|_| Error::CommitUnknown)
    }
}
