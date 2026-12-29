use super::*;
use core_types::Amount;

#[derive(sqlx::FromRow)]
pub struct Wallet {
    pub booked: String,
    pub held: String,
    pub available: String,
}
impl PgStore {
    pub async fn wallet(&self, user: i64) -> Result<Wallet> {
        Ok(sqlx::query_as("SELECT booked::text,held::text,(booked-held)::text available FROM wallets WHERE owner_id=$1")
            .bind(user).fetch_one(&self.ordinary).await?)
    }
}

// The caller owns the locked business root. Never update a wallet outside
// the transaction inserting its unique settlement and matching entry.
pub(super) async fn post(
    tx: &mut Tx<'_>,
    user: i64,
    kind: &str,
    id: i64,
    fee: &str,
    change: &Amount,
) -> Result<i64> {
    Ok(sqlx::query_scalar("WITH s AS (
        INSERT INTO settlements(business_kind,business_id,fee_kind,amount) VALUES($1,$2,$3,$4) RETURNING id
      ), entry AS (
        INSERT INTO entries(settlement_id,line_no,owner_id,change) SELECT id,1,$5,$4 FROM s RETURNING settlement_id
      ) UPDATE wallets SET booked=booked+$4 FROM entry WHERE owner_id=$5 RETURNING entry.settlement_id")
        .bind(kind).bind(id).bind(fee).bind(numeric(change)).bind(user).fetch_one(&mut **tx).await?)
}

#[derive(sqlx::FromRow)]
pub struct BalanceCheck {
    pub owner_id: i64,
    pub booked: String,
    pub held: String,
    pub expected_booked: String,
    pub expected_held: String,
    pub matched: bool,
}

impl PgStore {
    pub async fn adjust(
        &self,
        cmd: Command,
        user: i64,
        original: Option<i64>,
        change: Amount,
        reason: String,
    ) -> Result<i64> {
        let mut w = self.begin(cmd).await?;
        if w.fresh {
            if change.atoms() == 0 {
                return Err(Error::Invalid);
            }
            if let Some(settlement) = original {
                sqlx::query("SELECT 1 FROM entries WHERE settlement_id=$1 AND owner_id=$2")
                    .bind(settlement)
                    .bind(user)
                    .fetch_one(&mut *w.tx)
                    .await?;
            }
            let settlement =
                post(&mut w.tx, user, "adjustment", w.id, "adjustment", &change).await?;
            sqlx::query("INSERT INTO adjustments VALUES($1,$2,$3,$4,$5,$6)")
                .bind(w.id)
                .bind(w.command.actor)
                .bind(user)
                .bind(reason)
                .bind(original)
                .bind(settlement)
                .execute(&mut *w.tx)
                .await?;
        }
        w.commit().await
    }

    pub async fn reconcile(&self, actor: &identity::Actor) -> Result<Vec<BalanceCheck>> {
        Ok(sqlx::query_as(
            "SELECT owner_id,booked::text,held::text,expected_booked::text,expected_held::text,
            (booked=expected_booked AND held=expected_held) matched FROM wallet_reconciliation
            CROSS JOIN reconciliation_scope($1,$2) s
            WHERE s.site_wide OR owner_id=ANY(s.owners)
            ORDER BY matched,owner_id",
        )
        .bind(actor.id)
        .bind(actor.revision)
        .fetch_all(&self.ordinary)
        .await?)
    }
}
