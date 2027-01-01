mod call;
pub use call::*;

use core_types::{Amount, GroupId, InstantUtc, ItemId, OrderId, RefundId, SettlementId, UserId};

core_types::define_ids!(
    RegistrationId,
    RedemptionId,
    ReferralId,
    AdjustmentId,
    CorrectionId
);

pub enum FeeKind {
    Consumption,
    Cost,
    Principal,
    Bonus,
    Subscription,
    Rebate,
    Redemption,
    Adjustment,
    Reversal,
}

#[derive(Clone)]
pub enum Benefit {
    Principal(Amount),
    Bonus(Amount),
    Subscription {
        group: GroupId,
        days: u32,
    },
    Rebate {
        amount: Amount,
        frozen_until: InstantUtc,
    },
    Redemption(Amount),
    Adjustment(Amount),
}

/// Grant references are specific to the originating business operation.
///
/// ```compile_fail
/// use ledger::{GrantSource, RedemptionId};
/// let redemption = RedemptionId::try_from(1).unwrap();
/// let _ = GrantSource::Registration(redemption);
/// ```
pub enum GrantSource {
    Order { order: OrderId, item: ItemId },
    Registration(RegistrationId),
    Redemption(RedemptionId),
    Referral(ReferralId),
    Adjustment(AdjustmentId),
}

pub struct OriginalGrant {
    pub settlement: SettlementId,
    pub benefit: Benefit,
    pub recovered: Benefit,
}

pub enum ReverseAction {
    Refund(RefundId),
    Correction(CorrectionId),
}

pub struct Entry {
    pub kind: FeeKind,
    pub amount: Amount,
    pub original: Option<SettlementId>,
}

/// Entitlement grants and recoveries never finalize a call's hold.
pub struct BenefitPlan {
    pub entries: Vec<Entry>,
    pub benefit: Benefit,
    pub source: Option<GrantSource>,
}

pub struct Adjustment {
    pub actor: UserId,
    pub authority_revision: i64,
    pub owner: UserId,
    pub reason: String,
    pub original: Option<SettlementId>,
    pub change: Amount,
}

impl Adjustment {
    pub fn validate(&self) -> Result<(), GrantError> {
        FeeKind::Adjustment.validate_amount(&self.change)
    }
}

pub enum ReviewReason {
    UnknownAcceptance,
    IncompleteMeter,
    ConflictingEvidence,
    UnexpectedModel,
    HardCap,
    Overflow,
}

#[derive(Debug, thiserror::Error)]
pub enum GrantError {
    #[error("invalid grant source")]
    InvalidSource,
    #[error("invalid benefit")]
    InvalidBenefit,
    #[error("grant amount overflow")]
    Overflow,
}

#[derive(Debug, thiserror::Error)]
pub enum ReverseError {
    #[error("benefit cannot be recovered")]
    NonRecoverable,
    #[error("reversal exceeds the remaining benefit")]
    ExceedsRemaining,
    #[error("missing reversal evidence")]
    MissingEvidence,
}

impl FeeKind {
    fn validate_amount(&self, amount: &Amount) -> Result<(), GrantError> {
        if amount.atoms() == 0 || (amount.atoms() < 0 && !matches!(self, Self::Adjustment)) {
            Err(GrantError::InvalidBenefit)
        } else {
            Ok(())
        }
    }
}

impl Benefit {
    fn money(&self) -> Option<(&Amount, FeeKind)> {
        Some(match self {
            Self::Principal(amount) => (amount, FeeKind::Principal),
            Self::Bonus(amount) => (amount, FeeKind::Bonus),
            Self::Rebate { amount, .. } => (amount, FeeKind::Rebate),
            Self::Redemption(amount) => (amount, FeeKind::Redemption),
            Self::Adjustment(amount) => (amount, FeeKind::Adjustment),
            Self::Subscription { .. } => return None,
        })
    }
}

pub fn grant(source: GrantSource, benefit: Benefit) -> Result<BenefitPlan, GrantError> {
    let allowed = matches!(
        (&source, &benefit),
        (
            GrantSource::Order { .. },
            Benefit::Principal(_) | Benefit::Bonus(_) | Benefit::Subscription { .. }
        ) | (
            GrantSource::Registration(_),
            Benefit::Bonus(_) | Benefit::Subscription { .. }
        ) | (GrantSource::Referral(_), Benefit::Rebate { .. })
            | (
                GrantSource::Redemption(_),
                Benefit::Redemption(_) | Benefit::Subscription { .. }
            )
            | (GrantSource::Adjustment(_), Benefit::Adjustment(_))
    );
    if !allowed {
        return Err(GrantError::InvalidSource);
    }
    let mut entries = Vec::new();
    if let Some((amount, kind)) = benefit.money() {
        kind.validate_amount(amount)?;
        entries.push(Entry {
            kind,
            amount: amount.clone(),
            original: None,
        });
    } else if matches!(benefit, Benefit::Subscription { days: 0, .. }) {
        return Err(GrantError::InvalidBenefit);
    }
    Ok(BenefitPlan {
        entries,
        benefit,
        source: Some(source),
    })
}

pub fn reverse(
    original: &OriginalGrant,
    action: ReverseAction,
    share: Benefit,
) -> Result<BenefitPlan, ReverseError> {
    let mut entries = vec![];
    if matches!(action, ReverseAction::Refund(_))
        && matches!(share, Benefit::Adjustment(_) | Benefit::Redemption(_))
    {
        return Err(ReverseError::NonRecoverable);
    }
    let kind = std::mem::discriminant(&share);
    if kind != std::mem::discriminant(&original.benefit)
        || kind != std::mem::discriminant(&original.recovered)
    {
        return Err(ReverseError::NonRecoverable);
    }
    match (&original.benefit, &original.recovered, &share) {
        (
            Benefit::Subscription { group, days },
            Benefit::Subscription { group: g, days: d },
            Benefit::Subscription {
                group: target,
                days: count,
            },
        ) => {
            if group != g || group != target || *count == 0 || days.saturating_sub(*d) < *count {
                return Err(ReverseError::ExceedsRemaining);
            }
        }
        (start, past, current) => {
            let value = |b: &Benefit| {
                b.money()
                    .map(|(m, _)| m.clone())
                    .ok_or(ReverseError::MissingEvidence)
            };
            let (granted, recovered, delta) = (value(start)?, value(past)?, value(current)?);
            let left = granted
                .checked_sub(&recovered)
                .and_then(|a| a.checked_sub(&delta))
                .map_err(|_| ReverseError::NonRecoverable)?;
            if delta.atoms() <= 0 || recovered.atoms() < 0 || left.atoms() < 0 {
                return Err(ReverseError::ExceedsRemaining);
            }
            let amount = Amount::from_atoms(delta.currency().clone(), -delta.atoms())
                .map_err(|_| ReverseError::NonRecoverable)?;
            entries.push(Entry {
                kind: FeeKind::Reversal,
                amount,
                original: Some(original.settlement),
            });
        }
    }
    Ok(BenefitPlan {
        entries,
        benefit: share,
        source: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charge::usd;
    use core_types::{GroupId, ItemId, OrderId, RefundId, SettlementId};

    fn order() -> GrantSource {
        GrantSource::Order {
            order: OrderId::try_from(1).unwrap(),
            item: ItemId::try_from(2).unwrap(),
        }
    }

    fn refund() -> ReverseAction {
        ReverseAction::Refund(RefundId::try_from(3).unwrap())
    }

    #[test]
    fn principal_and_reversal_link_to_their_original_business() {
        let principal = |n| Benefit::Principal(usd(n).unwrap());
        let Ok(grant) = grant(order(), principal("10")) else {
            panic!("valid principal")
        };
        assert!(
            matches!(grant.source, Some(GrantSource::Order { order, item }) if order.get() == 1 && item.get() == 2)
        );
        assert_eq!(grant.entries.len(), 1);
        assert!(matches!(grant.entries[0].kind, FeeKind::Principal));
        assert_eq!(grant.entries[0].amount, usd("10").unwrap());
        let original = OriginalGrant {
            settlement: SettlementId::try_from(4).unwrap(),
            benefit: grant.benefit,
            recovered: principal("6"),
        };
        let reversal = reverse(&original, refund(), principal("4")).unwrap();
        assert!(reversal.source.is_none());
        assert_eq!(reversal.entries.len(), 1);
        let entry = &reversal.entries[0];
        assert!(matches!(entry.kind, FeeKind::Reversal));
        assert_eq!(entry.original, Some(original.settlement));
        assert_eq!(entry.amount, usd("-4").unwrap());
        assert!(matches!(
            reverse(&original, refund(), principal("5")),
            Err(ReverseError::ExceedsRemaining)
        ));
    }

    #[test]
    fn subscription_days_do_not_create_wallet_entries() {
        let days = |days| Benefit::Subscription {
            group: GroupId::try_from(1).unwrap(),
            days,
        };
        let Ok(grant) = grant(order(), days(10)) else {
            panic!("valid subscription")
        };
        assert!(grant.entries.is_empty());
        let original = OriginalGrant {
            settlement: SettlementId::try_from(4).unwrap(),
            benefit: grant.benefit,
            recovered: days(6),
        };
        assert!(
            reverse(&original, refund(), days(4))
                .unwrap()
                .entries
                .is_empty()
        );
        assert!(matches!(
            reverse(&original, refund(), days(5)),
            Err(ReverseError::ExceedsRemaining)
        ));
    }
}
