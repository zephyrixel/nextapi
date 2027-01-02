//! Material for running a claimed job, independent of the persistence adapter.
use super::PollClaim;
use pool::resources::proxies::Egress;

pub struct Access {
    pub owner_id: i64,
    pub provider: String,
    pub sealed: Vec<u8>,
    pub egress: Egress,
}

pub struct Job {
    pub id: i64,
    pub operation: String,
    pub model: String,
    pub upstream: String,
    pub remote_id: Option<String>,
    pub meter: ::ledger::MeterSpec,
    pub ceiling: i32,
    pub claim: i64,
    pub access: Access,
}

pub struct Artifact {
    pub status: super::video::Status,
    pub mime: Option<String>,
    pub sealed: Option<Vec<u8>>,
}

impl Job {
    pub fn poll_claim(&self) -> Result<PollClaim, core_types::IdError> {
        Ok(PollClaim {
            call: self.id.try_into()?,
            generation: self.claim,
        })
    }
}

pub struct Pending {
    pub id: i64,
    pub batch_id: i64,
    pub account: i64,
    pub provider: String,
    pub alias: String,
    pub upstream: String,
    pub sealed: Vec<u8>,
    pub protocol: String,
}

pub struct Remote {
    pub id: i64,
    pub model: String,
    pub protocol: String,
    pub access: Access,
}
