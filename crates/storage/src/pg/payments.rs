use super::*;
use commerce::{Receipt, top_up};

#[derive(sqlx::FromRow, PartialEq, Eq)]
pub struct Quote {
    pub instance_id: i64,
    pub merchant: String,
    pub revision: i64,
    pub currency: String,
    pub minor: i64,
}

#[derive(sqlx::FromRow)]
pub struct Checkout {
    #[sqlx(flatten)]
    pub quote: Quote,
    pub remote: Option<String>,
    pub sealed_action: Option<Vec<u8>>,
    pub transaction_ref: Option<String>,
}

pub struct RefundDispatch {
    pub order: i64,
    pub amount: i64,
    pub send: bool,
    pub checkout: Checkout,
}

impl PgStore {
    pub async fn checkout(&self, order: i64) -> Result<Option<Checkout>> {
        Ok(
            sqlx::query_as("SELECT * FROM external_checkouts WHERE order_id=$1")
                .bind(order)
                .fetch_optional(&self.ordinary)
                .await?,
        )
    }

    pub async fn save_checkout(
        &self,
        order: i64,
        remote: Option<&str>,
        action: &[u8],
    ) -> Result<()> {
        sqlx::query(
            "UPDATE external_checkouts SET remote=$2,sealed_action=$3 WHERE order_id=$1
            AND sealed_action IS NULL AND (remote IS NULL OR remote=$2) RETURNING order_id",
        )
        .bind(order)
        .bind(remote)
        .bind(action)
        .fetch_one(&self.ordinary)
        .await?;
        Ok(())
    }

    pub async fn confirm_external(&self, receipt: Receipt, revision: i64) -> Result<()> {
        let id = receipt.charge.order.get();
        let mut tx = self.callback.begin().await?;
        let row: orders::Order = sqlx::query_as(
            "SELECT id,owner_id,instance_id,product,minor_units,currency::text,
            created_at,expires_at,paid_at,cancelled_at FROM orders WHERE id=$1 FOR UPDATE",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let checkout: Checkout =
            sqlx::query_as("SELECT * FROM external_checkouts WHERE order_id=$1 FOR UPDATE")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
        let q = &checkout.quote;
        if row.instance_id != q.instance_id
            || receipt.charge.instance.0 != q.instance_id as u64
            || receipt.charge.merchant != q.merchant
            || revision != q.revision
            || receipt.amount.minor_units != i128::from(q.minor)
            || receipt.amount.scale != 2
            || receipt.amount.currency.code() != q.currency
            || receipt.transaction.trim().is_empty()
            || checkout.remote.is_some() && checkout.remote != receipt.charge.remote
            || row.minor_units != top_up::PRICE_MINOR
            || row.currency != "USD"
            || row.product != top_up::PRODUCT
        {
            return Err(Error::Conflict);
        }
        if row.paid_at.is_some() {
            return if checkout.transaction_ref.as_ref() == Some(&receipt.transaction) {
                Ok(())
            } else {
                Err(Error::Conflict)
            };
        }
        // A webhook may arrive before the create response. The signed remote id
        // then becomes immutable, including when a later create response arrives.
        let transaction: i64 = sqlx::query_scalar(
            "UPDATE external_checkouts SET transaction_ref=$2,
            remote=$3 WHERE order_id=$1 RETURNING nextval('entity_id')",
        )
        .bind(id)
        .bind(receipt.transaction)
        .bind(receipt.charge.remote)
        .fetch_one(&mut *tx)
        .await?;
        let principal = core_types::Amount::from_atoms(
            core_types::Currency::parse("USD").map_err(|_| Error::Invalid)?,
            i128::from(row.minor_units) * 1_000_000,
        )
        .map_err(|_| Error::Invalid)?;
        Self::post_order(tx, row, transaction, principal).await
    }

    // Persist the first dispatch before sending. All later workers may only query.
    pub async fn claim_refund(&self, action: i64) -> Result<Option<RefundDispatch>> {
        let mut tx = self.ordinary.begin().await?;
        let pending:Option<(i64,i64,bool)>=sqlx::query_as("SELECT r.order_id,
            (r.minor_units::numeric*e.minor/o.minor_units)::bigint,r.dispatched_at IS NULL
            FROM refunds r JOIN external_checkouts e ON e.order_id=r.order_id JOIN orders o ON o.id=r.order_id
            WHERE r.action_id=$1 AND r.settlement_id IS NULL AND r.declined_at IS NULL AND NOT EXISTS(
                SELECT FROM external_refund_results WHERE action_id=$1) FOR UPDATE OF r")
            .bind(action).fetch_optional(&mut *tx).await?;
        let Some((order, amount, send)) = pending else {
            return Ok(None);
        };
        let checkout = sqlx::query_as("SELECT * FROM external_checkouts WHERE order_id=$1")
            .bind(order)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query("UPDATE refunds SET dispatched_at=clock_timestamp() WHERE action_id=$1")
            .bind(action)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Some(RefundDispatch {
            order,
            amount,
            send,
            checkout,
        }))
    }

    pub async fn pending_external_refunds(&self) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT r.action_id FROM refunds r JOIN external_checkouts e USING(order_id)
            WHERE action_id IS NOT NULL AND settlement_id IS NULL AND declined_at IS NULL
            AND (dispatched_at IS NULL OR dispatched_at<now()-interval '2 minutes')
            AND NOT EXISTS(SELECT FROM external_refund_results x WHERE x.action_id=r.action_id)
            ORDER BY dispatched_at NULLS FIRST LIMIT 16",
        )
        .fetch_all(&self.recovery)
        .await?)
    }

    pub async fn record_refund(&self, action: i64, returned: bool) -> Result<()> {
        sqlx::query(
            "INSERT INTO external_refund_results(action_id,returned)
            SELECT r.action_id,$2 FROM refunds r JOIN external_checkouts e USING(order_id)
            WHERE action_id=$1 AND dispatched_at IS NOT NULL ON CONFLICT DO NOTHING",
        )
        .bind(action)
        .bind(returned)
        .execute(&self.callback)
        .await?;
        self.recover_refund(action).await
    }
}
