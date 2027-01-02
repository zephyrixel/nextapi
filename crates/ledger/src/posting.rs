mod call;
pub use call::*;

use core_types::{Amount, SettlementId, UserId};

core_types::define_ids!(AdjustmentId);

/// A wallet entry has one durable business reference and a fixed fee.
/// Keep these pairs together so an adapter cannot post a refund as a credit.
pub enum WalletSource {
    Order(i64),
    Refund(i64),
    Call(i64),
    Promotion(i64),
    Voucher(i64),
    Affiliate(i64),
    Adjustment(i64),
}

impl WalletSource {
    /// A cache read can settle at zero. Manual corrections may have either
    /// sign, but must change the balance.
    pub fn reference(self, change: &Amount) -> Option<(&'static str, i64, &'static str)> {
        let atoms = change.atoms();
        Some(match self {
            Self::Order(id) if atoms > 0 => ("order", id, "principal"),
            Self::Refund(id) if atoms < 0 => ("refund", id, "principal"),
            Self::Call(id) if atoms <= 0 => ("call", id, "usage"),
            Self::Promotion(id) if atoms > 0 => ("promotion", id, "credit"),
            Self::Voucher(id) if atoms > 0 => ("voucher", id, "credit"),
            Self::Affiliate(id) if atoms > 0 => ("affiliate", id, "transfer"),
            Self::Adjustment(id) if atoms != 0 => ("adjustment", id, "adjustment"),
            _ => return None,
        })
    }
}

pub struct Adjustment {
    pub actor: UserId,
    pub authority_revision: i64,
    pub owner: UserId,
    pub reason: String,
    pub original: Option<SettlementId>,
    pub change: Amount,
}

#[cfg(test)]
mod tests {
    use super::WalletSource;
    use crate::charge::usd;

    #[test]
    fn posting_direction_distinguishes_refunds_adjustments_and_zero_cost_calls() {
        let credit = usd("2").unwrap();
        let debit = usd("-2").unwrap();
        let zero = usd("0").unwrap();
        assert!(WalletSource::Order(7).reference(&debit).is_none());
        assert!(WalletSource::Refund(8).reference(&credit).is_none());
        assert_eq!(
            WalletSource::Refund(8).reference(&debit),
            Some(("refund", 8, "principal"))
        );
        assert!(WalletSource::Adjustment(9).reference(&zero).is_none());
        assert!(WalletSource::Adjustment(9).reference(&debit).is_some());
        assert!(WalletSource::Adjustment(9).reference(&credit).is_some());
        assert_eq!(
            WalletSource::Call(10).reference(&zero),
            Some(("call", 10, "usage"))
        );
    }
}
