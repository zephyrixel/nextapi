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

pub fn settle(_quote: &Quote, _meter: &Meter) -> Result<PostingPlan, ReviewReason> {
    todo!()
}

pub fn grant(_source: GrantSource, _benefit: Benefit) -> Result<PostingPlan, GrantError> {
    todo!()
}

pub fn reverse(
    _original: &OriginalGrant,
    _action: ReverseAction,
    _share: Benefit,
) -> Result<PostingPlan, ReverseError> {
    todo!()
}

pub trait LedgerStore: Send + Sync {
    fn adjust(
        &self,
        cmd: Adjustment,
    ) -> impl Future<Output = Result<PostingReceipt, LedgerError>> + Send;
}
