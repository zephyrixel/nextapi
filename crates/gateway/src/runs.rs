use crate::{Call, Finish, FinishError, LeaseError, LeaseSet, NoExecution, RateScope, Receipt};
use access::Grant;
use core_types::{AccountId, AttemptId, CallId, CapacityId, InstantUtc};
use getset::{CopyGetters, Getters};
use inference::Target;
use ledger::{CostEstimate, HoldAdjustment, HoldPlan, Quote};
use pool::{Revision, WaitPlan};
use std::time::Instant;

#[derive(Clone, Copy)]
pub struct Deadline {
    pub expires_at: InstantUtc,
    pub stop_before: Instant,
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

impl AttemptPlan {
    fn matches(&self, target: &Target) -> bool {
        self.account == target.account
            && self.capacity == target.capacity
            && self.material_revision == target.material.revision
    }
}

/// Storage can inspect the validated plan without acquiring the dispatch target.
#[derive(Getters, CopyGetters)]
pub struct AdmissionFacts {
    #[getset(get_copy = "pub")]
    operation: inference::OperationKind,
    #[getset(get_copy = "pub")]
    call: CallId,
    #[getset(get_copy = "pub")]
    generation: u64,
    #[getset(get = "pub")]
    grant: Grant,
    #[getset(get = "pub")]
    quote: Quote,
    #[getset(get = "pub")]
    hold: HoldPlan,
    #[getset(get = "pub")]
    first: AttemptPlan,
    #[getset(get_copy = "pub")]
    deadline: InstantUtc,
    capacities: Vec<CapacityId>,
}

impl AdmissionFacts {
    pub fn capacities(&self) -> &[CapacityId] {
        &self.capacities
    }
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
    pub adjustment: Option<HoldAdjustment>,
    pub deadline: InstantUtc,
}

// Storage borrows only the facts. A confirmed new commit consumes the original command.
pub struct Admission {
    facts: AdmissionFacts,
    target: Target,
}

impl Admission {
    #[allow(dead_code)]
    pub(crate) fn new(
        call: Call,
        hold: HoldPlan,
        first: AttemptPlan,
        mut capacities: Vec<CapacityId>,
        target: Target,
    ) -> Result<Self, AdmitError> {
        if !first.matches(&target) || call.quote.funding.mode() != hold.funding {
            return Err(AdmitError::InvalidPlan);
        }
        // Only finite resources are requested. Shared resources are locked once.
        capacities.sort_unstable();
        capacities.dedup();
        let facts = AdmissionFacts {
            operation: call.operation,
            call: call.id,
            generation: call.generation,
            grant: call.grant,
            quote: call.quote,
            hold,
            first,
            deadline: call.deadline,
            capacities,
        };
        Ok(Self { facts, target })
    }

    pub fn facts(&self) -> &AdmissionFacts {
        &self.facts
    }

    pub fn rate_scopes(&self) -> [RateScope; 3] {
        RateScope::admission(
            self.facts.grant.subject,
            self.target.group,
            self.target.account,
        )
    }

    pub fn committed(self, leases: LeaseSet, deadline: Deadline) -> Result<Admitted, AdmitError> {
        let granted = leases.slots().iter().map(|slot| slot.capacity());
        if !granted.eq(self.facts.capacities.iter().copied()) {
            return Err(LeaseError::CapacityMismatch.into());
        }
        let permit = LaunchPermit::new(
            self.facts.call,
            self.facts.generation,
            self.facts.deadline,
            self.facts.first.id,
            self.target,
            leases,
            deadline,
        )?;
        Ok(Admitted::Started(permit))
    }
}

pub struct Retry {
    facts: RetryFacts,
    target: Target,
}

impl Retry {
    #[allow(dead_code)]
    pub(crate) fn new(facts: RetryFacts, target: Target) -> Result<Self, RetryError> {
        let valid_next = match facts.from {
            RetryFrom::Waiting { expected_sequence } => facts.next.sequence == expected_sequence,
            RetryFrom::Active { attempt, .. } => facts.next.id != attempt,
        };
        if !valid_next || !facts.next.matches(&target) {
            return Err(RetryError::Stale);
        }
        Ok(Self { facts, target })
    }

    pub fn facts(&self) -> &RetryFacts {
        &self.facts
    }

    pub fn rate_scopes(&self) -> [RateScope; 1] {
        [RateScope::Account(self.target.account)]
    }

    pub fn committed(
        self,
        leases: LeaseSet,
        deadline: Deadline,
    ) -> Result<RetryDecision, RetryError> {
        let permit = LaunchPermit::new(
            self.facts.call,
            self.facts.generation,
            self.facts.deadline,
            self.facts.next.id,
            self.target,
            leases,
            deadline,
        )?;
        Ok(RetryDecision::Started(permit))
    }
}

/// The lease set binds the call and generation. Only the gateway can consume
/// the selected target. Cloning leases for renewal never copies this permit.
#[must_use]
#[derive(Getters, CopyGetters)]
pub struct LaunchPermit {
    #[getset(get_copy = "pub")]
    attempt: AttemptId,
    target: Target,
    #[getset(get = "pub")]
    leases: LeaseSet,
    #[getset(get_copy = "pub")]
    deadline: Deadline,
}

impl LaunchPermit {
    fn new(
        call: CallId,
        generation: u64,
        call_deadline: InstantUtc,
        attempt: AttemptId,
        target: Target,
        leases: LeaseSet,
        deadline: Deadline,
    ) -> Result<Self, LeaseError> {
        if deadline.expires_at > call_deadline {
            return Err(LeaseError::Expired);
        }
        leases.check_launch(call, generation, attempt, deadline.expires_at)?;
        Ok(Self {
            attempt,
            target,
            leases,
            deadline,
        })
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

#[derive(Debug, thiserror::Error)]
pub enum AdmitError {
    #[error("admission denied")]
    Denied,
    #[error("conflicting admission")]
    Conflict,
    #[error("attempt target or funding differs from the admission plan")]
    InvalidPlan,
    #[error("admission expired")]
    Expired,
    #[error("insufficient entitlement")]
    Insufficient,
    #[error("rate limit reached")]
    RateLimited,
    #[error("admission lock timed out")]
    LockTimeout,
    #[error("admission store unavailable")]
    Unavailable,
    #[error("admission commit outcome unknown")]
    CommitUnknown,
    #[error(transparent)]
    Lease(#[from] LeaseError),
}

#[derive(Debug, thiserror::Error)]
pub enum RetryError {
    #[error("stale retry plan")]
    Stale,
    #[error("output already bound")]
    AlreadyBound,
    #[error("attempt cannot safely be retried")]
    Unsafe,
    #[error("retry expired")]
    Expired,
    #[error("insufficient entitlement")]
    Insufficient,
    #[error("account rate limit reached")]
    RateLimited,
    #[error("retry store unavailable")]
    Unavailable,
    #[error("retry commit outcome unknown")]
    CommitUnknown,
    #[error(transparent)]
    Lease(#[from] LeaseError),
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

#[cfg(test)]
mod tests {
    use super::*;
    use core_types::GroupId;
    use inference::{
        AccessMode, MaterialId, MaterialRef, Platform, Protocol, ProxyPolicy, Transport,
    };

    fn waiting() -> (RetryFacts, Target) {
        let target = Target {
            group: GroupId::try_from(1).unwrap(),
            account: AccountId::try_from(2).unwrap(),
            capacity: CapacityId::try_from(3).unwrap(),
            material: MaterialRef {
                identity: MaterialId(4),
                revision: 1,
            },
            platform: Platform::Simulated,
            access: AccessMode::Direct,
            proxy: ProxyPolicy::Direct,
            protocol: Protocol::Chat,
            transport: Transport::Http,
            upstream_model: "test".into(),
            revision: 1,
        };
        let facts = RetryFacts {
            call: CallId::try_from(5).unwrap(),
            generation: 1,
            from: RetryFrom::Waiting {
                expected_sequence: 2,
            },
            next: AttemptPlan {
                id: AttemptId::try_from(6).unwrap(),
                sequence: 2,
                account: target.account,
                capacity: target.capacity,
                catalog_revision: Revision(1),
                binding_revision: None,
                material_revision: target.material.revision,
                cost: CostEstimate::Unknown,
            },
            adjustment: None,
            deadline: InstantUtc::from_micros(20).unwrap(),
        };
        (facts, target)
    }

    #[test]
    fn retry_rejects_stale_plans() {
        let (mut facts, target) = waiting();
        facts.next.sequence += 1;
        assert!(matches!(Retry::new(facts, target), Err(RetryError::Stale)));
        let (facts, mut target) = waiting();
        target.material.revision += 1;
        assert!(matches!(Retry::new(facts, target), Err(RetryError::Stale)));
    }

    #[test]
    fn retry_only_charges_account_and_cannot_extend_the_call() {
        let (facts, target) = waiting();
        let account = target.account;
        let leases = LeaseSet::new(facts.call, facts.generation, vec![]).unwrap();
        let deadline = Deadline {
            expires_at: facts.deadline,
            stop_before: Instant::now(),
        };
        let retry = Retry::new(facts, target).unwrap();
        assert_eq!(retry.rate_scopes(), [RateScope::Account(account)]);
        let late = Deadline {
            expires_at: InstantUtc::from_micros(21).unwrap(),
            ..deadline
        };
        assert!(matches!(
            retry.committed(leases.clone(), late),
            Err(RetryError::Lease(LeaseError::Expired))
        ));

        let (facts, target) = waiting();
        let expected = facts.next.id;
        let retry = Retry::new(facts, target).unwrap();
        let result = retry.committed(leases, deadline).unwrap();
        assert!(matches!(result, RetryDecision::Started(permit) if permit.attempt() == expected));
    }
}
