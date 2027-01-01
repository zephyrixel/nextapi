use super::*;
use commerce::top_up::{self, Decision, Payment};
use commerce::{Evidence, Offers, OrderWriter, PaymentWriter, Place, Placed, Quote};
use core_types::OrderId;
use core_types::{InstantUtc, UserId};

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

impl From<Order> for commerce::order::Summary {
    fn from(order: Order) -> Self {
        Self {
            id: order.id,
            product: order.product,
            minor_units: order.minor_units,
            currency: order.currency,
            created_at: order.created_at,
            expires_at: order.expires_at,
            paid_at: order.paid_at,
            cancelled_at: order.cancelled_at,
        }
    }
}

/// Placement has no authority to confirm payments or issue refunds.
///
/// ```compile_fail,E0599
/// async fn confirm(orders: &storage::PgOrders, payment: commerce::top_up::Payment) {
///     orders.confirm(payment).await.unwrap();
/// }
/// ```
#[derive(Clone)]
pub struct PgOrders {
    pub(super) ordinary: PgPool,
}

impl PgOrders {
    /// Resolve replays before entering the payment-method lock shared with publish_product.
    pub async fn place(
        &self,
        write: application::write::WriteMeta,
        place: Place<'_>,
        offers: Offers,
    ) -> Result<Placed> {
        let cmd = Command::new(
            write,
            place.buyer.get(),
            place.authority_revision,
            "place",
            None,
        );
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if !w.fresh {
            return Ok(Placed::Existing(
                w.commit_intent(&self.ordinary).await?.0.try_into()?,
            ));
        }
        sqlx::query(
            "SELECT 1 FROM operator_settings WHERE section='billing' AND enabled FOR SHARE",
        )
        .fetch_optional(&mut *w.tx)
        .await?
        .ok_or(Error::Denied)?;
        let instance: i64 =
            sqlx::query_scalar("SELECT id FROM simulated_instances WHERE method=$1 FOR UPDATE")
                .bind(place.method)
                .fetch_optional(&mut *w.tx)
                .await?
                .ok_or(Error::Invalid)?;
        let selected = match offers {
            Offers::Published(options) => {
                Some(select_quote(&mut w.tx, &place, instance, options).await?)
            }
            Offers::Simulated if place.accepts(top_up::PRODUCT, "1") => None,
            Offers::Simulated => return Err(Error::Denied),
        };
        let (credit, minutes) = match &selected {
            Some((_, q)) => (
                q.principal_minor
                    .checked_add(q.bonus_minor)
                    .ok_or(Error::Invalid)?,
                q.timeout_minutes,
            ),
            None => (top_up::PRICE_MINOR, 30),
        };
        let expires: Time = sqlx::query_scalar(
            "INSERT INTO orders(id,owner_id,instance_id,product,minor_units,currency,expires_at)
            VALUES ($1,$2,$3,$4,$5,'USD',now()+$6::integer * interval '1 minute') RETURNING expires_at",
        )
        .bind(w.id)
        .bind(w.command.actor)
        .bind(instance)
        .bind(place.product_id)
        .bind(credit)
        .bind(minutes)
        .fetch_one(&mut *w.tx)
        .await?;
        if let Some((_, q)) = &selected {
            sqlx::query("INSERT INTO external_checkouts(order_id,instance_id,merchant,revision,currency,minor,
                product_id,product_revision,title,principal_minor,bonus_minor,rate_ppm,fee_bps,timeout_minutes,issued_on)
                VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,(now() AT TIME ZONE 'UTC')::date)")
                .bind(w.id).bind(instance).bind(&q.merchant).bind(q.revision).bind(&q.currency).bind(q.minor)
                .bind(&q.product_id).bind(&q.product_revision).bind(&q.title).bind(q.principal_minor)
                .bind(q.bonus_minor).bind(q.rate_ppm).bind(q.fee_bps).bind(q.timeout_minutes)
                .execute(&mut *w.tx).await?;
        }
        let expires_at =
            InstantUtc::from_micros(expires.timestamp_micros()).map_err(|_| Error::Invalid)?;
        let (id, fresh) = w.commit_intent(&self.ordinary).await?;
        let order = id.try_into()?;
        if !fresh {
            return Ok(Placed::Existing(order));
        }
        Ok(Placed::New {
            order,
            expires_at,
            offer: selected.map(|(index, _)| index),
        })
    }
}

impl OrderWriter for PgOrders {
    type Error = Error;

    /// Once this update commits, retries can only query the original transaction.
    async fn dispatch_wechat(&self, order: OrderId, session: &[u8]) -> Result<InstantUtc> {
        let expiry:Time=sqlx::query_scalar("UPDATE external_checkouts e SET prepay_dispatched_at=clock_timestamp()
            FROM orders o JOIN sessions s ON s.user_id=o.owner_id
            JOIN users u ON u.id=s.user_id AND u.enabled AND u.revision=s.revision
            WHERE o.id=$1 AND s.digest=$2 AND s.expires_at>clock_timestamp()
              AND o.paid_at IS NULL AND o.cancelled_at IS NULL AND o.expires_at>clock_timestamp()
              AND e.order_id=o.id AND e.instance_id=5 AND e.prepay_dispatched_at IS NULL AND e.sealed_action IS NULL
            RETURNING o.expires_at")
            .bind(order.get()).bind(session).fetch_optional(&self.ordinary).await?.ok_or(Error::Denied)?;
        InstantUtc::from_micros(expiry.timestamp_micros()).map_err(|_| Error::Invalid)
    }

    async fn save_checkout(
        &self,
        order: OrderId,
        remote: Option<String>,
        action: Vec<u8>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE external_checkouts SET remote=$2,sealed_action=$3 WHERE order_id=$1
            AND sealed_action IS NULL AND (remote IS NULL OR remote=$2) RETURNING order_id",
        )
        .bind(order.get())
        .bind(remote)
        .bind(action)
        .fetch_one(&self.ordinary)
        .await?;
        Ok(())
    }
}

async fn select_quote(
    tx: &mut Tx<'_>,
    place: &Place<'_>,
    instance: i64,
    options: Vec<(Quote, Option<i64>)>,
) -> Result<(usize, Quote)> {
    let publication =
        sqlx::query("SELECT * FROM product_publications WHERE method=$1 AND product=$2")
            .bind(place.method)
            .bind(place.product_id)
            .try_map(payments::publication)
            .fetch_optional(&mut **tx)
            .await?;
    let issued: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT revision,sum(minor)::bigint FROM external_checkouts
         WHERE instance_id=$1 AND issued_on=(now() AT TIME ZONE 'UTC')::date
         GROUP BY revision",
    )
    .bind(instance)
    .fetch_all(&mut **tx)
    .await?;
    place
        .select(instance, options, publication.as_ref(), &issued)
        .ok_or(Error::Denied)
}

impl PgOrders {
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
}

#[derive(Clone)]
pub struct PgPayments {
    pub(super) ordinary: PgPool,
    pub(super) callback: PgPool,
}

impl PgPayments {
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
        self.capture(owner.try_into()?, id.try_into()?)
            .await?
            .ok_or(Error::Missing)
    }
}

impl PaymentWriter for PgPayments {
    type Error = Error;
    async fn unpaid(&self, owner: UserId, order: OrderId) -> Result<Option<commerce::Charge>> {
        let paid: bool = sqlx::query_scalar(
            "SELECT paid_at IS NOT NULL FROM orders WHERE owner_id=$1 AND id=$2",
        )
        .bind(owner.get())
        .bind(order.get())
        .fetch_one(&self.ordinary)
        .await?;
        if paid {
            return Ok(None);
        }
        let checkout: checkout::Checkout =
            sqlx::query_as("SELECT * FROM external_checkouts WHERE order_id=$1")
                .bind(order.get())
                .fetch_one(&self.ordinary)
                .await?;
        Ok(Some(commerce::Charge {
            order,
            quote: checkout.quote,
            remote: checkout.remote,
        }))
    }

    async fn capture(&self, owner: UserId, order: OrderId) -> Result<Option<Payment>> {
        let row: Option<(i64, i64, i64)> = sqlx::query_as(
            "SELECT c.instance_id,c.transaction_id,c.minor_units
            FROM simulated_captures c JOIN orders o ON o.id=c.order_id
            WHERE o.owner_id=$1 AND o.id=$2 AND c.currency=o.currency",
        )
        .bind(owner.get())
        .bind(order.get())
        .fetch_optional(&self.callback)
        .await?;
        Ok(row.map(|(instance, transaction, minor)| Payment {
            order,
            instance,
            transaction,
            minor,
        }))
    }

    async fn confirm(&self, evidence: Evidence) -> Result<()> {
        let fact = match evidence {
            Evidence::External(receipt, revision) => {
                return self.confirm_external(receipt, revision).await;
            }
            Evidence::Capture(payment) => payment,
        };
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
        self.post_order(tx, row, fact.transaction, principal).await
    }
}

impl PgPayments {
    pub(super) async fn post_order(
        &self,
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
        if tx.commit().await.is_err() {
            let recorded:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM receipts WHERE order_id=$1 AND transaction_id=$2 AND instance_id=$3)")
                .bind(row.id).bind(transaction).bind(row.instance_id).fetch_one(&self.callback).await?;
            if !recorded {
                return Err(Error::CommitUnknown);
            }
        }
        Ok(())
    }
}

impl application::checkout::ManageOrders for PgOrders {
    async fn orders(
        &self,
        actor: &access::Actor,
        query: commerce::order::Query,
    ) -> std::result::Result<Vec<commerce::order::Summary>, application::write::Failure> {
        Ok(sqlx::query_as::<_, Order>("SELECT id,owner_id,orders.instance_id,product,coalesce(e.minor,minor_units) minor_units,
            coalesce(e.currency,orders.currency)::text currency,created_at,expires_at,paid_at,cancelled_at
            FROM orders LEFT JOIN external_checkouts e ON e.order_id=id WHERE ($1::bigint IS NULL OR id<$1) AND created_at<=$2
              AND ($3::timestamptz IS NULL OR created_at>=$3) AND ($4::timestamptz IS NULL OR created_at<$4)
              AND ($5::boolean IS NULL OR (paid_at IS NOT NULL)=$5)
              AND orders.instance_id IN (SELECT visible_order_instances($7,$8))
            ORDER BY id DESC LIMIT $6").bind(query.before).bind(query.at).bind(query.from).bind(query.to).bind(query.paid).bind(query.limit)
            .bind(actor.id).bind(actor.revision)
            .fetch_all(&self.ordinary).await.map_err(Error::from)?.into_iter().map(Into::into).collect())
    }

    /// Only reconnect a missing projection to the original receipt and
    /// settlement. Absence of a receipt is never payment confirmation.
    async fn restore_fulfillment(
        &self,
        actor: &access::Actor,
        meta: WriteMeta,
        order: i64,
    ) -> std::result::Result<i64, application::write::Failure> {
        let cmd = Command::by(meta, actor, "fulfill", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT 1 FROM orders WHERE id=$1 FOR UPDATE")
                .bind(order)
                .fetch_one(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            let settlement:i64=sqlx::query_scalar("SELECT s.id FROM orders o
                JOIN receipts r ON r.order_id=o.id AND r.instance_id=o.instance_id AND r.minor_units=o.minor_units
                JOIN settlements s ON s.business_kind='order' AND s.business_id=o.id AND s.fee_kind='principal'
                JOIN entries e ON e.settlement_id=s.id AND e.owner_id=o.owner_id AND e.change=s.amount
                WHERE o.id=$1 AND o.paid_at IS NOT NULL AND s.amount*100=o.minor_units")
                .bind(order).fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Conflict)?;
            sqlx::query("INSERT INTO fulfillments VALUES($1,'principal',$2) ON CONFLICT(order_id,benefit_id) DO NOTHING")
                .bind(order).bind(settlement).execute(&mut *w.tx).await.map_err(Error::from)?;
        }
        Ok(w.commit().await?)
    }
}
