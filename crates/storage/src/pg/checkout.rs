use super::Time;
use commerce::Quote;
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
