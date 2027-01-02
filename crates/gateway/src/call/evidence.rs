//! Evidence belongs to one attempt. A repeated pull is idempotent only
//! with the same bound, cumulative usage and provider-confirmed discounts.
use super::{CallState, Lease, ServiceTier, TransitionError, Usage};
use ledger::MeterSpec;

impl CallState {
    pub fn check_extension(
        self,
        current: Lease,
        requested: Lease,
        expired: bool,
        bound: bool,
        confirmed: Option<Usage>,
    ) -> Result<(), TransitionError> {
        if current != requested || expired || self != Self::Running {
            return Err(TransitionError::Stale);
        }
        if bound != confirmed.is_some() {
            return Err(TransitionError::Conflict);
        }
        Ok(())
    }
}

pub struct Checkpoint {
    pub bound: u32,
    pub usage: Usage,
}

impl Checkpoint {
    pub fn valid(&self, meter: MeterSpec) -> bool {
        let used = self.usage;
        meter.validate(&crate::meter::usage(used)).is_ok()
            && used.total > 0
            && used.total < self.bound
            && used.input.is_some_and(|input| {
                input <= used.total && used.cached_input.is_none_or(|n| n <= input)
            })
    }

    /// The bound identifies the pull even if a price break made the
    /// additional hold zero. A new pull must fit inside the last approval.
    pub fn should_record(&self, previous: Option<Self>) -> Result<bool, TransitionError> {
        let Some(previous) = previous else {
            return Ok(true);
        };
        let old = previous.usage;
        let next = self.usage;
        if old.input != next.input || old.tier != next.tier || old.cached_input != next.cached_input
        {
            return Err(TransitionError::Conflict);
        }
        if self.bound == previous.bound && next.total == old.total {
            return Ok(false);
        }
        if self.bound > previous.bound && next.total > old.total && next.total <= previous.bound {
            return Ok(true);
        }
        Err(TransitionError::Conflict)
    }
}

pub struct ReviewEvidence {
    pub total: Option<u32>,
    pub input: Option<u32>,
    pub tier: Option<ServiceTier>,
    pub cached_input: Option<u32>,
}

impl ReviewEvidence {
    /// Manual evidence can complete a missing split or increase the total.
    /// Only the original attempt can attest a discount.
    pub fn reconcile(
        self,
        mut usage: Usage,
        rate: &ledger::Rate,
    ) -> Result<Usage, TransitionError> {
        if self.total.is_some_and(|n| usage.total < n)
            || self
                .input
                .zip(usage.input)
                .is_some_and(|(prior, given)| prior != given)
        {
            return Err(TransitionError::Conflict);
        }
        usage.input = self.input.or(usage.input);
        if rate.requires_input() && usage.input.is_none() {
            return Err(TransitionError::Conflict);
        }
        usage.tier = self.tier;
        usage.cached_input = self.cached_input;
        Ok(usage)
    }
}
