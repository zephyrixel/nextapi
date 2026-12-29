use crate::{Meter, Quote, WindowRef};
use core_types::{
    Amount, AttemptId, CallId, GroupId, InstantUtc, ItemId, OrderId, RefundId, SettlementId, UserId,
};

pub enum BusinessRef {
    Call(CallId),
    Attempt(AttemptId),
    Item(ItemId),
    Order(OrderId),
    Refund(RefundId),
    Adjustment(u64),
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

pub enum GrantSource {
    Order { order: OrderId, item: ItemId },
    Registration(u64),
    Redemption(u64),
    Referral(u64),
    Adjustment(u64),
}

pub struct OriginalGrant {
    pub settlement: SettlementId,
    pub benefit: Benefit,
    pub recovered: Benefit,
}

pub enum ReverseAction {
    Refund(RefundId),
    Correction(u64),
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
    pub operation: u64,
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

pub enum GrantError {
    InvalidSource,
    InvalidBenefit,
    Overflow,
}

pub enum ReverseError {
    NonRecoverable,
    ExceedsRemaining,
    MissingEvidence,
}

pub enum LedgerError {
    Denied,
    Conflict,
    Unavailable,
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
