use crate::{RefundFact, Tender};
use core_types::{InstantUtc, OrderId, RefundId, UserId};
use ledger::Benefit;

pub enum RefundState {
    Requested,
    Approved,
    Frozen,
    Submitted,
    PendingReview,
    Succeeded,
    Failed,
    Declined,
}

pub struct Refund {
    pub id: RefundId,
    pub operation: u64,
    pub original: crate::Receipt,
    pub applicant: UserId,
    pub approver: Option<UserId>,
    pub requested: Tender,
    pub pending: Tender,
    pub refunded: Tender,
    pub frozen: Vec<Benefit>,
    pub recovered: Vec<Benefit>,
    pub state: RefundState,
    pub result: Option<RefundFact>,
    pub review_at: Option<InstantUtc>,
}

pub struct PrepareRefund {
    pub operation: u64,
    pub order: OrderId,
    pub applicant: UserId,
    pub approver: UserId,
    pub amount: Tender,
    pub reason: String,
    pub authority_revision: u64,
}

pub struct RefundPlan {
    pub refund: Refund,
    pub remaining: Tender,
    pub generation: u64,
}

pub struct ResolveRefund {
    pub id: RefundId,
    pub generation: u64,
    pub fact: RefundFact,
}

pub enum RefundError {
    Denied,
    Pending,
    ExceedsRemaining,
    RecoveryRequired,
    Conflict,
    CommitUnknown,
    Unavailable,
}
