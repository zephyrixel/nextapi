use super::*;
use commerce::{Charge, PendingCheckout, Quote};
use sqlx::{Row, postgres::PgRow};

fn quote(row: &PgRow) -> sqlx::Result<Quote> {
    Ok(Quote {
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
    })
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
