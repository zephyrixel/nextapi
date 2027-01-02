use super::*;
use commerce::{Charge, PendingCheckout, Quote};
use sqlx::{Row, postgres::PgRow};

projection!(QuoteRow => Quote {
    product_id: String, product_revision: String, title: String, principal_minor: i64,
    bonus_minor: i64, rate_ppm: i64, fee_bps: i32, timeout_minutes: i32, instance_id: i64,
    merchant: String, revision: i64, currency: String, minor: i64,
});

fn quote(row: &PgRow) -> sqlx::Result<Quote> {
    <QuoteRow as sqlx::FromRow<_>>::from_row(row).map(Into::into)
}

pub(super) fn pending(row: PgRow) -> sqlx::Result<PendingCheckout> {
    Ok(PendingCheckout {
        quote: quote(&row)?,
        sealed_action: row.try_get("sealed_action")?,
        prepay_dispatched: row
            .try_get::<Option<Time>, _>("prepay_dispatched_at")?
            .is_some(),
    })
}

pub(super) fn charge(row: &PgRow) -> Result<Charge> {
    Ok(Charge {
        order: row.try_get::<i64, _>("order_id")?.try_into()?,
        quote: quote(row)?,
        remote: row.try_get("remote")?,
    })
}
