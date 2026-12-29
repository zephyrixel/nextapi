use crate::{DeliveryRecord, Evidence, LeaseSet, NoExecution};
use core_types::{Amount, AttemptId, CallId, ItemId, JobId, SettlementId};
use ledger::ReviewReason;

pub enum Resolution {
    Settle(Evidence),
    Release {
        attempt: AttemptId,
        proof: NoLiability,
    },
    Review {
        attempt: AttemptId,
        acceptance: inference::Acceptance,
        reason: ReviewReason,
        partial: Option<ledger::Meter>,
    },
}

pub enum NoLiability {
    NotExecuted(NoExecution),
    ConfirmedNoCharge,
}

pub struct Finish {
    pub item: Option<ItemId>,
    pub leases: LeaseSet,
    pub output: DeliveryRecord,
    pub resolution: Resolution,
    /// Actual cost when confirmed. Unknown is distinct from zero.
    pub cost: Option<Amount>,
}

pub enum Billing {
    Unreserved,
    Held,
    Settled {
        settlement: SettlementId,
        net: Amount,
    },
    Released,
    Review(ReviewReason),
    HandedOff(JobId),
    CommitUnknown,
}

pub struct Receipt {
    pub call: CallId,
    pub billing: Billing,
    pub source: Option<AttemptId>,
}

pub enum FinishError {
    Conflict,
    Stale,
    Unavailable,
    CommitUnknown,
}

pub struct Outcome {
    pub call: CallId,
    pub delivery: DeliveryRecord,
    pub billing: Billing,
}
