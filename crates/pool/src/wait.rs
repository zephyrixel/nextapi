use core_types::{CallId, CapacityId};
use std::time::Instant;

#[derive(Clone, Copy)]
pub struct WaitPlan {
    pub call: CallId,
    pub capacity: CapacityId,
    pub deadline: Instant,
}

/// Both outcomes request a new admission check. Neither grants a slot.
#[derive(Debug, Eq, PartialEq)]
pub enum Wake {
    CapacityChanged,
    LeaseBoundary,
}

#[derive(Debug, Eq, PartialEq)]
pub enum WaitError {
    Full,
    Expired,
    Unavailable,
}

pub trait WaitRoom: Send + Sync {
    type Ticket: Send;

    fn join(&self, plan: WaitPlan) -> impl Future<Output = Result<Self::Ticket, WaitError>> + Send;
    fn wait(
        &self,
        ticket: &mut Self::Ticket,
        until: Instant,
    ) -> impl Future<Output = Result<Wake, WaitError>> + Send;
    fn leave(&self, ticket: Self::Ticket) -> impl Future<Output = ()> + Send;
}
