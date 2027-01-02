use super::*;
use ::ledger::{Adjustment, AdjustmentId, WalletSource};
use core_types::Amount;
use core_types::UserId;

use ::ledger::reconciliation::Wallet;
use sqlx::Row;

#[derive(Clone)]
pub struct PgLedger {
    pub(super) ordinary: PgPool,
}

impl PgLedger {
    pub async fn wallet(self, user: UserId) -> Result<Wallet> {
        Ok(sqlx::query("SELECT booked::text,held::text,(booked-held)::text available FROM wallets WHERE owner_id=$1")
            .bind(user.get()).try_map(|row| Ok(Wallet { booked: row.try_get("booked")?, held: row.try_get("held")?, available: row.try_get("available")? })).fetch_one(&self.ordinary).await?)
    }
}

// The caller owns the locked business root. Never update a wallet outside
// the transaction inserting its unique settlement and matching entry.
pub(super) async fn post(
    tx: &mut Tx<'_>,
    user: i64,
    source: WalletSource,
    change: &Amount,
) -> Result<i64> {
    let (kind, id, fee) = source.reference(change).ok_or(Error::Invalid)?;
    Ok(sqlx::query_scalar("WITH s AS (
        INSERT INTO settlements(business_kind,business_id,fee_kind,amount) VALUES($1,$2,$3,$4) RETURNING id
      ), entry AS (
        INSERT INTO entries(settlement_id,line_no,owner_id,change) SELECT id,1,$5,$4 FROM s RETURNING settlement_id
      ) UPDATE wallets SET booked=booked+$4 FROM entry WHERE owner_id=$5 RETURNING entry.settlement_id")
        .bind(kind).bind(id).bind(fee).bind(numeric(change)).bind(user).fetch_one(&mut **tx).await?)
}

#[derive(Clone)]
pub struct PgAdjustments {
    pub(super) ordinary: PgPool,
}

impl PgAdjustments {
    pub async fn adjust(
        self,
        (operation, adjustment): (WriteMeta, Adjustment),
    ) -> std::result::Result<AdjustmentId, application::write::Failure> {
        let cmd = Command::new(
            operation,
            adjustment.actor.get(),
            adjustment.authority_revision,
            "adjust",
            None,
        );
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let owner = adjustment.owner.get();
            let original = adjustment.original.map(core_types::SettlementId::get);
            if let Some(settlement) = original {
                sqlx::query("SELECT 1 FROM entries WHERE settlement_id=$1 AND owner_id=$2")
                    .bind(settlement)
                    .bind(owner)
                    .fetch_one(&mut *w.tx)
                    .await
                    .map_err(Error::from)?;
            }
            let settlement = post(
                &mut w.tx,
                owner,
                WalletSource::Adjustment(w.id),
                &adjustment.change,
            )
            .await?;
            sqlx::query("INSERT INTO adjustments VALUES($1,$2,$3,$4,$5,$6)")
                .bind(w.id)
                .bind(w.command.actor)
                .bind(owner)
                .bind(adjustment.reason)
                .bind(original)
                .bind(settlement)
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
        }
        Ok(w.commit().await?.try_into().map_err(Error::from)?)
    }
}

#[derive(Clone)]
pub struct PgReconciliation {
    pub(super) ordinary: PgPool,
}
