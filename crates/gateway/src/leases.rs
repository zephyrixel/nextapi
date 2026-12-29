//! Immutable ownership snapshots. Liveness and session ownership are checked under lock by Runs.
use core_types::{AttemptId, CallId, CapacityId, InstantUtc, SessionId};
use getset::CopyGetters;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Holder {
    Call(CallId),
    Attempt(AttemptId),
    Session(SessionId),
}

#[derive(Clone, Copy, Debug, CopyGetters)]
#[getset(get_copy = "pub")]
pub struct SlotLease {
    capacity: CapacityId,
    holder: Holder,
    generation: u64,
    expires_at: InstantUtc,
    requires_stop_confirmation: bool,
}

impl SlotLease {
    pub fn new(
        capacity: CapacityId,
        holder: Holder,
        generation: u64,
        expires_at: InstantUtc,
        requires_stop_confirmation: bool,
    ) -> Self {
        Self {
            capacity,
            holder,
            generation,
            expires_at,
            requires_stop_confirmation,
        }
    }
}

/// Validated slot ownership, exposed only through read-only accessors.
///
/// ```compile_fail
/// fn change_generation(leases: &mut gateway::LeaseSet) {
///     leases.generation += 1;
/// }
/// ```
#[derive(Clone, Debug, CopyGetters)]
pub struct LeaseSet {
    #[getset(get_copy = "pub")]
    call: CallId,
    #[getset(get_copy = "pub")]
    generation: u64,
    slots: Vec<SlotLease>,
}

impl LeaseSet {
    /// Unlimited resources have no slot. A call waiting to retry can hold only user slots.
    pub fn new(
        call: CallId,
        generation: u64,
        mut slots: Vec<SlotLease>,
    ) -> Result<Self, LeaseError> {
        slots.sort_unstable_by_key(SlotLease::capacity);
        if slots
            .windows(2)
            .any(|pair| pair[0].capacity == pair[1].capacity)
        {
            return Err(LeaseError::DuplicateCapacity);
        }
        let mut attempt = None;
        for slot in &slots {
            if slot.generation != generation {
                return Err(LeaseError::Stale);
            }
            match slot.holder {
                Holder::Call(owner) if owner != call => return Err(LeaseError::WrongOwner),
                Holder::Attempt(owner) if *attempt.get_or_insert(owner) != owner => {
                    return Err(LeaseError::WrongOwner);
                }
                _ => {}
            }
        }
        Ok(Self {
            call,
            generation,
            slots,
        })
    }

    pub fn slots(&self) -> &[SlotLease] {
        &self.slots
    }

    pub(crate) fn check_launch(
        &self,
        call: CallId,
        generation: u64,
        attempt: AttemptId,
        expires_at: InstantUtc,
    ) -> Result<(), LeaseError> {
        if self.call != call {
            return Err(LeaseError::WrongOwner);
        }
        if self.generation != generation {
            return Err(LeaseError::Stale);
        }
        for slot in &self.slots {
            if matches!(slot.holder, Holder::Attempt(owner) if owner != attempt) {
                return Err(LeaseError::WrongOwner);
            }
            if slot.expires_at < expires_at {
                return Err(LeaseError::Expired);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub enum LeaseError {
    #[error("lease generation is stale")]
    Stale,
    #[error("lease does not cover the required deadline")]
    Expired,
    #[error("lease belongs to a different call or attempt")]
    WrongOwner,
    #[error("duplicate capacity in lease set")]
    DuplicateCapacity,
    #[error("granted capacities differ from the admission request")]
    CapacityMismatch,
    #[error("lease store unavailable")]
    Unavailable,
    #[error("lease commit outcome unknown")]
    CommitUnknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_inconsistent_slots_and_checks_launch_ownership() {
        let call = CallId::try_from(1).unwrap();
        let other = CallId::try_from(2).unwrap();
        let attempt = AttemptId::try_from(3).unwrap();
        let end = InstantUtc::from_micros(10).unwrap();
        let slot = SlotLease::new(
            CapacityId::try_from(1).unwrap(),
            Holder::Call(call),
            4,
            end,
            false,
        );
        assert_eq!(
            LeaseSet::new(call, 4, vec![slot, slot]).unwrap_err(),
            LeaseError::DuplicateCapacity
        );
        assert_eq!(
            LeaseSet::new(other, 4, vec![slot]).unwrap_err(),
            LeaseError::WrongOwner
        );
        assert_eq!(
            LeaseSet::new(call, 5, vec![slot]).unwrap_err(),
            LeaseError::Stale
        );

        let account = SlotLease::new(
            CapacityId::try_from(2).unwrap(),
            Holder::Attempt(attempt),
            4,
            end,
            true,
        );
        let foreign = SlotLease {
            holder: Holder::Attempt(AttemptId::try_from(4).unwrap()),
            ..slot
        };
        assert_eq!(
            LeaseSet::new(call, 4, vec![account, foreign]).unwrap_err(),
            LeaseError::WrongOwner
        );
        let set = LeaseSet::new(call, 4, vec![account, slot]).unwrap();
        assert_eq!(set.slots()[0].capacity(), slot.capacity());
        assert!(set.check_launch(call, 4, attempt, end).is_ok());
        assert_eq!(
            set.check_launch(other, 4, attempt, end),
            Err(LeaseError::WrongOwner)
        );
        assert_eq!(
            set.check_launch(call, 5, attempt, end),
            Err(LeaseError::Stale)
        );
        assert_eq!(
            set.check_launch(call, 4, AttemptId::try_from(4).unwrap(), end),
            Err(LeaseError::WrongOwner)
        );
        assert_eq!(
            set.check_launch(call, 4, attempt, InstantUtc::from_micros(11).unwrap()),
            Err(LeaseError::Expired)
        );
        assert!(LeaseSet::new(call, 4, vec![]).is_ok());
    }
}
