use core_types::{CallId, CapacityId, InstantUtc};
use std::time::Instant;
pub struct WaitPlan {
    pub call: CallId,
    pub capacity: CapacityId,
    pub limit: u32,
    pub next_expiry: Option<InstantUtc>,
    pub deadline: Instant,
}

pub struct WaitTicket {
    pub call: CallId,
    pub capacity: CapacityId,
    pub generation: u64,
    pub expires_at: InstantUtc,
}

pub enum Wake {
    CapacityChanged,
    LeaseBoundary,
}

pub enum WaitError {
    Full,
    Expired,
    Cancelled,
    Unavailable,
}

pub trait WaitRoom: Send + Sync {
    fn join(&self, plan: WaitPlan) -> impl Future<Output = Result<WaitTicket, WaitError>> + Send;
    fn wait(
        &self,
        ticket: &WaitTicket,
        deadline: Instant,
    ) -> impl Future<Output = Result<Wake, WaitError>> + Send;
    fn leave(&self, ticket: WaitTicket) -> impl Future<Output = Result<(), WaitError>> + Send;
}
