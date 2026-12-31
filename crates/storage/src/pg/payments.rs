use super::*;
use commerce::{Publication, Quote, Receipt};
use sqlx::{Row, postgres::PgRow};

pub struct Checkout {
    pub quote: Quote,
    pub remote: Option<String>,
    pub sealed_action: Option<Vec<u8>>,
    pub transaction_ref: Option<String>,
    pub prepay_dispatched_at: Option<Time>,
}

impl sqlx::FromRow<'_, PgRow> for Checkout {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        Ok(Self {
            quote: Quote {
                product_id: row.try_get("product_id")?,
                product_revision: row.try_get("product_revision")?,
                title: row.try_get("title")?,
                principal_minor: row.try_get("principal_minor")?,
                bonus_minor: row.try_get("bonus_minor")?,
                rate_ppm: row.try_get("rate_ppm")?,
                fee_bps: row.try_get("fee_bps")?,
                timeout_minutes: row.try_get("timeout_minutes")?,
                instance_id: row.try_get("instance_id")?,
                merchant: row.try_get("merchant")?,
                revision: row.try_get("revision")?,
                currency: row.try_get("currency")?,
                minor: row.try_get("minor")?,
            },
            remote: row.try_get("remote")?,
            sealed_action: row.try_get("sealed_action")?,
            transaction_ref: row.try_get("transaction_ref")?,
            prepay_dispatched_at: row.try_get("prepay_dispatched_at")?,
        })
    }
}

impl PgPayments {
    pub async fn begin_wechat(
        &self,
        order: i64,
        session: &[u8],
        state: &[u8],
        browser: &[u8],
    ) -> Result<()> {
        sqlx::query("INSERT INTO wechat_order_flows(order_id,state_digest,browser_digest,session_digest,expires_at)
            SELECT o.id,$3,$4,$2,least(o.expires_at,now()+interval '5 minutes')
            FROM orders o JOIN external_checkouts e ON e.order_id=o.id JOIN sessions s ON s.user_id=o.owner_id
            JOIN users u ON u.id=o.owner_id AND u.enabled AND u.revision=s.revision
            WHERE o.id=$1 AND e.instance_id=5 AND s.digest=$2 AND s.expires_at>now()
              AND o.expires_at>now() AND o.paid_at IS NULL AND o.cancelled_at IS NULL
              AND e.prepay_dispatched_at IS NULL AND e.sealed_action IS NULL
            ON CONFLICT(order_id) DO UPDATE SET state_digest=excluded.state_digest,browser_digest=excluded.browser_digest,
              session_digest=excluded.session_digest,expires_at=excluded.expires_at RETURNING order_id")
            .bind(order).bind(session).bind(state).bind(browser).fetch_optional(&self.ordinary).await?.ok_or(Error::Denied)?;
        Ok(())
    }

    pub async fn take_wechat(
        &self,
        state: &[u8],
        browser: &[u8],
        session: Option<&[u8]>,
    ) -> Result<(i64, Vec<u8>)> {
        sqlx::query_as("DELETE FROM wechat_order_flows WHERE state_digest=$1 AND browser_digest=$2 AND expires_at>now()
            AND ($3::bytea IS NULL OR session_digest=$3) RETURNING order_id,session_digest")
            .bind(state).bind(browser).bind(session).fetch_optional(&self.ordinary).await?.ok_or(Error::Authentication)
    }

    pub async fn billing_enabled(&self) -> Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT enabled FROM operator_settings WHERE section='billing'")
                .fetch_one(&self.ordinary)
                .await?,
        )
    }

    pub async fn checkout(&self, order: i64) -> Result<Option<Checkout>> {
        Ok(
            sqlx::query_as("SELECT * FROM external_checkouts WHERE order_id=$1")
                .bind(order)
                .fetch_optional(&self.ordinary)
                .await?,
        )
    }
}

impl PgPayments {
    pub(super) async fn confirm_external(&self, receipt: Receipt, revision: u64) -> Result<()> {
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
        let credit = commerce::CreditOrder {
            instance: row.instance_id,
            product: &row.product,
            credit: row.minor_units,
            currency: &row.currency,
            paid: row.paid_at.is_some(),
        };
        let charge = commerce::Charge {
            order: id.try_into()?,
            quote: checkout.quote,
            remote: checkout.remote,
        };
        let Some(principal) = commerce::ConfirmPayment::plan(
            credit,
            &charge,
            checkout.transaction_ref.as_deref(),
            &receipt,
            revision,
        )?
        else {
            return Ok(());
        };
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
        self.post_order(tx, row, transaction, principal).await
    }
}

pub(super) fn publication(row: PgRow) -> sqlx::Result<Publication> {
    Ok(Publication {
        method: row.try_get("method")?,
        product: row.try_get("product")?,
        base_revision: row.try_get("base_revision")?,
        revision: row.try_get("revision")?,
        title: row.try_get("title")?,
        bonus_minor: row.try_get("bonus_minor")?,
        enabled: row.try_get("enabled")?,
    })
}

impl PgPayments {
    pub async fn publications(&self) -> Result<Vec<Publication>> {
        Ok(sqlx::query("SELECT * FROM product_publications")
            .try_map(publication)
            .fetch_all(&self.ordinary)
            .await?)
    }
    pub async fn publish_product(&self, cmd: Command, p: Publication) -> Result<()> {
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT 1 FROM simulated_instances WHERE method=$1 FOR UPDATE")
                .bind(&p.method)
                .fetch_one(&mut *w.tx)
                .await?;
            sqlx::query("WITH replaced AS (
                UPDATE product_publications SET revision=nextval('entity_id'),title=$4,bonus_minor=$5,enabled=$6,base_revision=$3
                WHERE method=$1 AND product=$2 AND revision=$7 RETURNING revision
            ), added AS (
                INSERT INTO product_publications(method,product,base_revision,title,bonus_minor,enabled)
                SELECT $1,$2,$3,$4,$5,$6 WHERE $7=0 ON CONFLICT DO NOTHING RETURNING revision
            ) SELECT * FROM replaced UNION ALL SELECT * FROM added")
                .bind(p.method).bind(p.product).bind(p.base_revision).bind(p.title).bind(p.bonus_minor).bind(p.enabled).bind(p.revision)
                .fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
        }
        w.commit().await?;
        Ok(())
    }
}

impl From<commerce::PaymentIssue> for Error {
    fn from(issue: commerce::PaymentIssue) -> Self {
        use commerce::PaymentIssue::*;
        match issue {
            Missing => Self::Missing,
            Conflict => Self::Conflict,
            NoRail => Self::Denied,
            Unavailable => Self::Unavailable,
            Invalid => Self::Invalid,
        }
    }
}

impl From<Error> for commerce::NoticeOutcome {
    fn from(error: Error) -> Self {
        match error {
            Error::Conflict | Error::Missing | Error::Invalid => Self::Rejected,
            _ => Self::Retry,
        }
    }
}
