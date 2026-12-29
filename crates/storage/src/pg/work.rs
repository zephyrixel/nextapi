use super::PgStore;
use core_types::InstantUtc;

pub enum Queue {
    Recovery,
    Projection,
    Notification,
    Refresh,
    Payment,
    Fulfillment,
    Refund,
    Media,
    Cleanup,
}

pub struct WorkerId(pub u64);
pub struct Claim {
    pub id: u64,
    pub queue: Queue,
    pub owner: WorkerId,
    pub generation: u64,
    pub expires_at: InstantUtc,
}

pub enum WorkResult {
    Complete,
    RetryAt(InstantUtc),
    ConfirmExternal,
    Review,
}

pub enum WorkError {
    Stale,
    Expired,
    Unavailable,
    CommitUnknown,
}

impl PgStore {
    pub async fn claim(
        &self,
        _queue: Queue,
        _limit: u32,
        _owner: WorkerId,
    ) -> Result<Vec<Claim>, WorkError> {
        todo!()
    }

    pub async fn complete(&self, _claim: Claim, _result: WorkResult) -> Result<(), WorkError> {
        todo!()
    }
}
