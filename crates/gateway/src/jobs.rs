use crate::LeaseSet;
use core_types::{AttemptId, CallId, InstantUtc, ItemId, JobId, SettlementId};
use inference::JobHandle;
use pool::Binding;

pub enum JobState {
    Unsubmitted,
    Submitting,
    Accepted,
    Running,
    Completed,
    Cancelled,
    Failed,
    Unknown,
}

pub enum CompletionRule {
    ConfirmedUsage,
    SuccessfulItems,
    OutputDuration,
}

pub struct JobItem {
    pub item: ItemId,
    pub number: u32,
    pub client_reference: Option<String>,
    pub hold: core_types::Amount,
    pub state: JobState,
    pub settlement: Option<SettlementId>,
}

pub enum JobOwner {
    Request(AttemptId),
    Worker {
        generation: u64,
        expires_at: InstantUtc,
    },
    Review,
}

pub struct AcceptedJob {
    pub attempt: AttemptId,
    pub job: JobId,
    pub handle: JobHandle,
    pub binding: Binding,
    pub leases: LeaseSet,
    pub completion: CompletionRule,
    pub owner: JobOwner,
    pub retain_until: InstantUtc,
    pub confirm_at: InstantUtc,
    pub items: Vec<JobItem>,
}

pub struct JobRef {
    pub job: JobId,
    pub call: CallId,
    pub generation: u64,
}

pub enum JobError {
    Stale,
    Ownership,
    Conflict,
    Unavailable,
    CommitUnknown,
}

pub trait MediaJobs: Send + Sync {
    fn handoff(&self, cmd: AcceptedJob) -> impl Future<Output = Result<JobRef, JobError>> + Send;
}
