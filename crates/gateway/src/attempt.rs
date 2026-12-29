use crate::{Deadline, Delivery, LaunchPermit};
use core_types::{AccountId, AttemptId, CallId};
use inference::{Acceptance, Connector, Exchange, Failure, Fault, Prepared};

pub enum AttemptState {
    Prepared,
    PossiblySent,
    Rejected,
    Accepted,
    Unknown,
    Complete,
    Interrupted,
}

pub struct AttemptOutcome {
    pub acceptance: Acceptance,
    pub cause: Option<Fault>,
}

pub struct Attempt {
    pub call: CallId,
    pub id: AttemptId,
    pub sequence: u32,
    pub account: AccountId,
    pub binding_revision: Option<pool::Revision>,
    pub generation: u64,
    pub state: AttemptState,
    pub outcome: AttemptOutcome,
    pub cost: Option<core_types::Amount>,
}

/// Only these two outcomes can justify another attempt.
pub enum NoExecution {
    NotSent,
    RejectedBeforeExecution,
}

pub struct ReplayFacts {
    pub attempt: Attempt,
    pub client_present: bool,
    pub delivery: Delivery,
    pub replayable: bool,
    pub binding_allows_change: bool,
    pub deadline: Deadline,
}

// The only transition from a fresh permit into a connector call.
#[allow(dead_code)]
pub(super) async fn dispatch<C: Connector>(
    connector: &C,
    permit: LaunchPermit,
    input: Prepared,
    clock: &impl crate::Clock,
) -> Result<Exchange<C::Source>, Failure> {
    if clock.monotonic() >= permit.deadline().stop_before {
        return Err(Failure {
            acceptance: Acceptance::NotSent,
            fault: Fault::Timeout,
            safe_hint: None,
            retry_after: None,
        });
    }
    connector.open(permit.into_target(), input).await
}
