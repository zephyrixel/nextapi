use super::*;
use commerce::top_up::{self, Decision, Payment};
use core_types::OrderId;

#[derive(sqlx::FromRow)]
pub struct Order {
    pub id: i64,
    pub owner_id: i64,
    pub instance_id: i64,
    pub product: String,
    pub minor_units: i64,
    pub currency: String,
    pub created_at: Time,
    pub expires_at: Time,
    pub paid_at: Option<Time>,
    pub cancelled_at: Option<Time>,
}

impl PgStore {
    pub async fn place(&self, cmd: Command, method: &str) -> Result<i64> {
        Ok(self.place_order(cmd, method, None).await?.0)
    }

    /// Serialize capacity selection per method, across all serving replicas.
    /// Count issued quotes, including cancelled ones that can still be paid.
    /// A replay is resolved before consulting the currently published offers.
    pub async fn place_order(
        &self,
        cmd: Command,
        method: &str,
        offers: Option<&[(payments::Quote, Option<i64>)]>,
    ) -> Result<(i64, Option<usize>)> {
        let mut w = self.begin(cmd).await?;
        if !w.fresh {
            return Ok((w.commit().await?, None));
        }
        sqlx::query(
            "SELECT 1 FROM operator_settings WHERE section='billing' AND enabled FOR SHARE",
        )
        .fetch_optional(&mut *w.tx)
        .await?
        .ok_or(Error::Denied)?;
        let instance: i64 =
            sqlx::query_scalar("SELECT id FROM simulated_instances WHERE method=$1 FOR UPDATE")
                .bind(method)
                .fetch_optional(&mut *w.tx)
                .await?
                .ok_or(Error::Invalid)?;
        let selected = if let Some(options) = offers {
            let requested = options.first().ok_or(Error::Denied)?.0.product_id.as_str();
            let version: Option<(bool, String)> = sqlx::query_as(
                "SELECT enabled,revision::text||':'||base_revision
                FROM product_publications WHERE method=$1 AND product=$2",
            )
            .bind(method)
            .bind(requested)
            .fetch_optional(&mut *w.tx)
            .await?;
            if version.is_some_and(|(active, v)| !active || v != options[0].0.product_revision) {
                return Err(Error::Denied);
            }
            let loads: Vec<(i64, i64)> = sqlx::query_as(
                "SELECT revision,sum(minor)::bigint FROM external_checkouts
                 WHERE instance_id=$1 AND issued_on=(now() AT TIME ZONE 'UTC')::date
                 GROUP BY revision",
            )
            .bind(instance)
            .fetch_all(&mut *w.tx)
            .await?;
            let (index, _) = options
                .iter()
                .enumerate()
                .filter_map(|(index, (q, cap))| {
                    let used = loads
                        .iter()
                        .find(|(rev, _)| *rev == q.revision)
                        .map_or(0, |(_, n)| *n);
                    (q.instance_id == instance
                        && used.checked_add(q.minor)? <= cap.unwrap_or(i64::MAX))
                    .then_some((index, (used, q.revision)))
                })
                .min_by_key(|(_, rank)| *rank)
                .ok_or(Error::Denied)?;
            Some((index, &options[index].0))
        } else {
            None
        };
        let (product, credit, minutes) = match selected {
            Some((_, q)) => (
                q.product_id.as_str(),
                q.principal_minor
                    .checked_add(q.bonus_minor)
                    .ok_or(Error::Invalid)?,
                q.timeout_minutes,
            ),
            None => (top_up::PRODUCT, top_up::PRICE_MINOR, 30),
        };
        sqlx::query(
            "INSERT INTO orders(id,owner_id,instance_id,product,minor_units,currency,expires_at)
            VALUES ($1,$2,$3,$4,$5,'USD',now()+$6::integer * interval '1 minute')",
        )
        .bind(w.id)
        .bind(w.command.actor)
        .bind(instance)
        .bind(product)
        .bind(credit)
        .bind(minutes)
        .execute(&mut *w.tx)
        .await?;
        if let Some((_, q)) = selected {
            sqlx::query("INSERT INTO external_checkouts(order_id,instance_id,merchant,revision,currency,minor,
                product_id,product_revision,title,principal_minor,bonus_minor,rate_ppm,fee_bps,timeout_minutes,issued_on)
                VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,(now() AT TIME ZONE 'UTC')::date)")
                .bind(w.id).bind(instance).bind(&q.merchant).bind(q.revision).bind(&q.currency).bind(q.minor)
                .bind(&q.product_id).bind(&q.product_revision).bind(&q.title).bind(q.principal_minor)
                .bind(q.bonus_minor).bind(q.rate_ppm).bind(q.fee_bps).bind(q.timeout_minutes)
                .execute(&mut *w.tx).await?;
        }
        Ok((w.commit().await?, selected.map(|(index, _)| index)))
    }

    pub async fn order(&self, owner: i64, id: i64) -> Result<Order> {
        Ok(sqlx::query_as("SELECT id,owner_id,orders.instance_id,product,coalesce(e.minor,minor_units) minor_units,
             coalesce(e.currency,orders.currency)::text currency,created_at,expires_at,paid_at,cancelled_at
             FROM orders LEFT JOIN external_checkouts e ON e.order_id=id WHERE owner_id=$1 AND id=$2")
            .bind(owner).bind(id).fetch_one(&self.ordinary).await?)
    }

    pub async fn cancel_order(&self, owner: i64, id: i64) -> Result<()> {
        sqlx::query(
            "UPDATE orders SET cancelled_at=coalesce(cancelled_at,clock_timestamp())
            WHERE owner_id=$1 AND id=$2 AND paid_at IS NULL RETURNING id",
        )
        .bind(owner)
        .bind(id)
        .fetch_one(&self.ordinary)
        .await?;
        Ok(())
    }

    /// The simulated payer can complete an already opened checkout after
    /// cancellation. A query alone never creates a successful transaction.
    pub async fn simulate_capture(&self, owner: i64, id: i64) -> Result<Payment> {
        sqlx::query(
            "INSERT INTO simulated_captures(order_id,instance_id,minor_units,currency)
            SELECT id,instance_id,minor_units,currency FROM orders WHERE owner_id=$1 AND id=$2
            AND NOT EXISTS(SELECT FROM external_checkouts WHERE order_id=$2)
            ON CONFLICT(order_id) DO NOTHING",
        )
        .bind(owner)
        .bind(id)
        .execute(&self.callback)
        .await?;
        self.capture(owner, id).await?.ok_or(Error::Missing)
    }

    pub async fn capture(&self, owner: i64, id: i64) -> Result<Option<Payment>> {
        let row: Option<(i64, i64, i64)> = sqlx::query_as(
            "SELECT c.instance_id,c.transaction_id,c.minor_units
            FROM simulated_captures c JOIN orders o ON o.id=c.order_id
            WHERE o.owner_id=$1 AND o.id=$2 AND c.currency=o.currency",
        )
        .bind(owner)
        .bind(id)
        .fetch_optional(&self.callback)
        .await?;
        let order = OrderId::try_from(id).map_err(|_| Error::Invalid)?;
        Ok(row.map(|(instance, transaction, minor)| Payment {
            order,
            instance,
            transaction,
            minor,
        }))
    }

    pub async fn confirm(&self, fact: Payment) -> Result<()> {
        let mut tx = self.callback.begin().await?;
        let row:Order=sqlx::query_as("SELECT id,owner_id,instance_id,product,minor_units,currency::text,created_at,expires_at,paid_at,cancelled_at FROM orders WHERE id=$1 AND NOT EXISTS(SELECT FROM external_checkouts WHERE order_id=$1) FOR UPDATE")
            .bind(fact.order.get()).fetch_one(&mut *tx).await?;
        let transaction = sqlx::query_scalar(
            "SELECT transaction_id FROM simulated_captures
            WHERE order_id=$1 AND instance_id=$2 AND minor_units=$3 AND currency='USD'",
        )
        .bind(row.id)
        .bind(row.instance_id)
        .bind(row.minor_units)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Conflict)?;
        let expected = Payment {
            order: OrderId::try_from(row.id).map_err(|_| Error::Invalid)?,
            transaction,
            instance: row.instance_id,
            minor: row.minor_units,
        };
        let principal = match top_up::confirm(expected, fact, row.paid_at.is_some()) {
            Decision::Duplicate => return Ok(()),
            Decision::Mismatch => return Err(Error::Conflict),
            Decision::Post(amount) => amount,
        };
        Self::post_order(tx, row, fact.transaction, principal).await
    }
    pub(super) async fn post_order(
        mut tx: Tx<'_>,
        row: Order,
        transaction: i64,
        principal: core_types::Amount,
    ) -> Result<()> {
        sqlx::query("INSERT INTO receipts(instance_id,transaction_id,order_id,minor_units) VALUES($1,$2,$3,$4)")
            .bind(row.instance_id).bind(transaction).bind(row.id).bind(row.minor_units).execute(&mut *tx).await?;
        let settlement = ledger::post(
            &mut tx,
            row.owner_id,
            "order",
            row.id,
            "principal",
            &principal,
        )
        .await?;
        sqlx::query("INSERT INTO fulfillments VALUES($1,'principal',$2)")
            .bind(row.id)
            .bind(settlement)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "WITH paid AS (UPDATE orders SET paid_at=clock_timestamp() WHERE id=$1 RETURNING id)
            INSERT INTO outbox(source,kind) SELECT id,'funded' FROM paid",
        )
        .bind(row.id)
        .execute(&mut *tx)
        .await?;
        affiliates::accrue(&mut tx, row.owner_id, row.id, row.minor_units).await?;
        tx.commit().await.map_err(|_| Error::CommitUnknown)
    }
}

impl PgStore {
    pub async fn orders(
        &self,
        actor: &identity::Actor,
        cursor: (Option<i64>, Time),
        from: Option<Time>,
        to: Option<Time>,
        paid: Option<bool>,
        limit: i64,
    ) -> Result<Vec<Order>> {
        Ok(sqlx::query_as("SELECT id,owner_id,orders.instance_id,product,coalesce(e.minor,minor_units) minor_units,
            coalesce(e.currency,orders.currency)::text currency,created_at,expires_at,paid_at,cancelled_at
            FROM orders LEFT JOIN external_checkouts e ON e.order_id=id WHERE ($1::bigint IS NULL OR id<$1) AND created_at<=$2
              AND ($3::timestamptz IS NULL OR created_at>=$3) AND ($4::timestamptz IS NULL OR created_at<$4)
              AND ($5::boolean IS NULL OR (paid_at IS NOT NULL)=$5)
              AND orders.instance_id IN (SELECT visible_order_instances($7,$8))
            ORDER BY id DESC LIMIT $6").bind(cursor.0).bind(cursor.1).bind(from).bind(to).bind(paid).bind(limit)
            .bind(actor.id).bind(actor.revision)
            .fetch_all(&self.ordinary).await?)
    }

    /// Only reconnect a missing projection to the original receipt and
    /// settlement. Absence of a receipt is never payment confirmation.
    pub async fn restore_fulfillment(&self, cmd: Command, order: i64) -> Result<i64> {
        let mut w = self.begin(cmd).await?;
        if w.fresh {
            sqlx::query("SELECT 1 FROM orders WHERE id=$1 FOR UPDATE")
                .bind(order)
                .fetch_one(&mut *w.tx)
                .await?;
            let settlement:i64=sqlx::query_scalar("SELECT s.id FROM orders o
                JOIN receipts r ON r.order_id=o.id AND r.instance_id=o.instance_id AND r.minor_units=o.minor_units
                JOIN settlements s ON s.business_kind='order' AND s.business_id=o.id AND s.fee_kind='principal'
                JOIN entries e ON e.settlement_id=s.id AND e.owner_id=o.owner_id AND e.change=s.amount
                WHERE o.id=$1 AND o.paid_at IS NOT NULL AND s.amount*100=o.minor_units")
                .bind(order).fetch_optional(&mut *w.tx).await?.ok_or(Error::Conflict)?;
            sqlx::query("INSERT INTO fulfillments VALUES($1,'principal',$2) ON CONFLICT(order_id,benefit_id) DO NOTHING")
                .bind(order).bind(settlement).execute(&mut *w.tx).await?;
        }
        w.commit().await
    }
}
