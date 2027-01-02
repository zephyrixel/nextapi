//! Material for running a claimed job, independent of the persistence adapter.
use super::{DownloadError, PollClaim};
use core_types::CallId;
use pool::resources::proxies::Egress;

pub struct Access {
    pub owner_id: i64,
    pub provider: String,
    pub sealed: Vec<u8>,
    pub egress: Egress,
}

pub struct Job {
    pub claim: PollClaim,
    pub operation: String,
    pub model: String,
    pub upstream: String,
    pub remote_id: Option<String>,
    pub meter: ::ledger::MeterSpec,
    pub ceiling: i32,
    pub access: Access,
}

pub struct Artifact {
    pub status: super::video::Status,
    pub mime: Option<String>,
    pub sealed: Option<Vec<u8>>,
}

impl Artifact {
    pub fn into_content(self, operation: &str) -> Result<(String, Vec<u8>), DownloadError> {
        if !self.status.belongs_to(operation) {
            return Err(DownloadError::Missing);
        }
        if self.status.state != crate::CallState::Settled {
            return Err(DownloadError::Pending);
        }
        self.mime.zip(self.sealed).ok_or(DownloadError::Missing)
    }
}

pub struct Pending {
    pub call: CallId,
    pub batch_id: i64,
    pub account: i64,
    pub provider: String,
    pub alias: String,
    pub upstream: String,
    pub sealed: Vec<u8>,
    pub protocol: String,
}

pub struct Remote {
    pub call: CallId,
    pub model: String,
    pub protocol: String,
    pub access: Access,
}
