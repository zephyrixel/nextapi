use crate::{Finish, FinishError, NoExecution, Receipt};
use access::Grant;
use core_types::{AccountId, AttemptId, CallId, CapacityId, InstantUtc, SessionId};
use inference::Target;
use ledger::{CostEstimate, Demand, Quote};
use pool::{Revision, WaitPlan};
use std::time::Instant;

#[derive(Clone, Copy)]
pub enum Holder {
    Call(CallId),
    Attempt(AttemptId),
    Session(SessionId),
}

#[derive(Clone, Copy)]
pub struct SlotLease {
    pub capacity: CapacityId,
    pub holder: Holder,
    pub generation: u64,
    pub expires_at: InstantUtc,
    pub requires_stop_confirmation: bool,
}

#[derive(Clone)]
pub struct LeaseSet {
    pub call: CallId,
    pub generation: u64,
    pub slots: Vec<SlotLease>,
}

#[derive(Clone, Copy)]
pub struct Deadline {
    pub expires_at: InstantUtc,
    pub stop_before: Instant,
}

pub enum RateScope {
    User(core_types::UserId),
    UserGroup(core_types::UserId, core_types::GroupId),
    Account(AccountId),
}

pub struct RpmBucket {
    pub scope: RateScope,
    pub start: InstantUtc,
    pub limit: u32,
    pub used: u32,
}

pub struct AttemptPlan {
    pub id: AttemptId,
    pub sequence: u32,
    pub account: AccountId,
    pub capacity: CapacityId,
    pub catalog_revision: Revision,
    pub binding_revision: Option<Revision>,
    pub material_revision: u64,
    pub cost: CostEstimate,
}

pub struct AdmissionFacts {
    pub operation: inference::OperationKind,
    pub call: CallId,
    pub grant: Grant,
    pub quote: Quote,
    pub demand: Demand,
    pub first: AttemptPlan,
    pub deadline: InstantUtc,
    pub capacities: Vec<CapacityId>,
}

pub enum RetryFrom {
    Active {
        attempt: AttemptId,
        proof: NoExecution,
        cost: Option<core_types::Amount>,
    },
    Waiting {
        expected_sequence: u32,
    },
}

pub struct RetryFacts {
    pub call: CallId,
    pub generation: u64,
    pub from: RetryFrom,
    pub next: AttemptPlan,
    pub additional: Option<Demand>,
    pub deadline: InstantUtc,
}

// Storage borrows only the facts. A confirmed new commit consumes the original command.
pub struct Admission {
    facts: AdmissionFacts,
    target: Target,
}

impl Admission {
    #[allow(dead_code)]
    pub(crate) fn new(facts: AdmissionFacts, target: Target) -> Self {
        Self { facts, target }
    }

    pub fn facts(&self) -> &AdmissionFacts {
        &self.facts
    }

    pub fn committed(self, leases: LeaseSet, deadline: Deadline) -> Admitted {
        Admitted::Started(LaunchPermit {
            attempt: self.facts.first.id,
            target: self.target,
            leases,
            deadline,
        })
    }
}

pub struct Retry {
    facts: RetryFacts,
    target: Target,
}

impl Retry {
    #[allow(dead_code)]
    pub(crate) fn new(facts: RetryFacts, target: Target) -> Self {
        Self { facts, target }
    }

    pub fn facts(&self) -> &RetryFacts {
        &self.facts
    }

    pub fn committed(self, leases: LeaseSet, deadline: Deadline) -> RetryDecision {
        RetryDecision::Started(LaunchPermit {
            attempt: self.facts.next.id,
            target: self.target,
            leases,
            deadline,
        })
    }
}

/// The lease set binds the call and generation. Only the gateway can consume
/// the selected target. Cloning leases for renewal never copies this permit.
#[must_use]
pub struct LaunchPermit {
    attempt: AttemptId,
    target: Target,
    leases: LeaseSet,
    deadline: Deadline,
}

impl LaunchPermit {
    pub fn attempt(&self) -> AttemptId {
        self.attempt
    }

    pub fn leases(&self) -> &LeaseSet {
        &self.leases
    }

    pub fn deadline(&self) -> Deadline {
        self.deadline
    }

    pub(super) fn into_target(self) -> Target {
        self.target
    }
}

pub enum Admitted {
    Started(LaunchPermit),
    Existing(CallId),
    Waiting(WaitPlan),
}

pub enum RetryDecision {
    Started(LaunchPermit),
    Waiting(WaitPlan),
}

pub enum AdmitError {
    Denied,
    Conflict,
    Expired,
    Insufficient,
    RateLimited,
    LockTimeout,
    Unavailable,
    CommitUnknown,
}

pub enum RetryError {
    Stale,
    AlreadyBound,
    Unsafe,
    Expired,
    Insufficient,
    Unavailable,
    CommitUnknown,
}

pub enum LeaseError {
    Stale,
    Expired,
    WrongOwner,
    Unavailable,
    CommitUnknown,
}

pub trait Runs: Send + Sync {
    fn admit(&self, cmd: Admission) -> impl Future<Output = Result<Admitted, AdmitError>> + Send;
    fn begin_retry(
        &self,
        cmd: Retry,
    ) -> impl Future<Output = Result<RetryDecision, RetryError>> + Send;
    fn renew(&self, owned: LeaseSet) -> impl Future<Output = Result<Deadline, LeaseError>> + Send;
    fn finish(&self, cmd: Finish) -> impl Future<Output = Result<Receipt, FinishError>> + Send;
}
