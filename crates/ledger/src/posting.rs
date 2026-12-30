use crate::{Meter, Quote, WindowRef};
use core_types::{
    Amount, AttemptId, CallId, GroupId, InstantUtc, ItemId, OrderId, RefundId, SettlementId, UserId,
};

core_types::define_ids!(
    RegistrationId,
    RedemptionId,
    ReferralId,
    AdjustmentId,
    CorrectionId
);

pub enum BusinessRef {
    Call(CallId),
    Attempt(AttemptId),
    Item(ItemId),
    Order(OrderId),
    Refund(RefundId),
    Adjustment(AdjustmentId),
}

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

pub struct WindowDelta {
    pub window: WindowRef,
    pub used: Amount,
    pub held: Amount,
}

pub struct PostingPlan {
    pub entries: Vec<Entry>,
    pub windows: Vec<WindowDelta>,
    pub rounding_difference: Option<Amount>,
    pub benefit: Option<Benefit>,
    pub source: Option<GrantSource>,
}

pub struct PostingReceipt {
    pub id: SettlementId,
    pub business: BusinessRef,
    pub at: InstantUtc,
    pub net: Option<Amount>,
}

pub struct Adjustment {
    pub operation: AdjustmentId,
    pub actor: UserId,
    pub authority_revision: u64,
    pub owner: UserId,
    pub reason: String,
    pub original: Option<SettlementId>,
    pub change: Amount,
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

#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    #[error("posting denied")]
    Denied,
    #[error("conflicting posting")]
    Conflict,
    #[error("ledger unavailable")]
    Unavailable,
    #[error("posting commit outcome unknown")]
    CommitUnknown,
}

pub fn settle(quote: &Quote, meter: &Meter) -> Result<PostingPlan, ReviewReason> {
    use crate::{Completeness, Funding, ModelBasis};
    match meter.completeness {
        Completeness::Complete => {}
        Completeness::Missing(_) => return Err(ReviewReason::IncompleteMeter),
        Completeness::Conflicting => return Err(ReviewReason::ConflictingEvidence),
    }
    let rule = if matches!(quote.rule.basis, ModelBasis::Response) {
        let model = meter
            .response_model
            .as_ref()
            .ok_or(ReviewReason::UnexpectedModel)?;
        quote
            .allowed_responses
            .iter()
            .find(|r| r.model == *model)
            .ok_or(ReviewReason::UnexpectedModel)?
    } else {
        &quote.rule
    };
    if meter.confirmed_tier != rule.tier {
        return Err(ReviewReason::ConflictingEvidence);
    }
    let amount = rule.amount(meter).map_err(|err| match err {
        crate::PricingError::Overflow => ReviewReason::Overflow,
        _ => ReviewReason::ConflictingEvidence,
    })?;
    if amount.atoms() > quote.ceiling.atoms()
        && (!quote.windows.is_empty() || matches!(rule.basis, ModelBasis::Response))
    {
        return Err(ReviewReason::HardCap);
    }
    let debit = |value: &Amount| {
        Amount::from_atoms(value.currency().clone(), -value.atoms())
            .map_err(|_| ReviewReason::Overflow)
    };
    let mut entries = Vec::new();
    if matches!(quote.funding, Funding::Wallet(_)) {
        entries.push(Entry {
            kind: FeeKind::Consumption,
            amount: debit(&amount)?,
            original: None,
        })
    }
    let held = debit(&quote.ceiling)?;
    let windows = quote
        .windows
        .iter()
        .map(|window| WindowDelta {
            window: window.clone(),
            used: amount.clone(),
            held: held.clone(),
        })
        .collect();
    Ok(PostingPlan {
        entries,
        windows,
        rounding_difference: None,
        benefit: None,
        source: None,
    })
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

pub fn grant(source: GrantSource, benefit: Benefit) -> Result<PostingPlan, GrantError> {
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
        if amount.atoms() == 0 || (amount.atoms() < 0 && !matches!(kind, FeeKind::Adjustment)) {
            return Err(GrantError::InvalidBenefit);
        }
        entries.push(Entry {
            kind,
            amount: amount.clone(),
            original: None,
        });
    } else if matches!(benefit, Benefit::Subscription { days: 0, .. }) {
        return Err(GrantError::InvalidBenefit);
    }
    Ok(PostingPlan {
        entries,
        windows: vec![],
        rounding_difference: None,
        benefit: Some(benefit),
        source: Some(source),
    })
}

pub fn reverse(
    original: &OriginalGrant,
    action: ReverseAction,
    share: Benefit,
) -> Result<PostingPlan, ReverseError> {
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
    Ok(PostingPlan {
        entries,
        windows: vec![],
        rounding_difference: None,
        benefit: Some(share),
        source: None,
    })
}

pub trait LedgerStore: Send + Sync {
    fn adjust(
        &self,
        cmd: Adjustment,
    ) -> impl Future<Output = Result<PostingReceipt, LedgerError>> + Send;
}
