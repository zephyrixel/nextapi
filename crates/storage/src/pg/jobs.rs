use super::PgStore;
use gateway::{AcceptedJob, JobError, JobRef, MediaJobs};

impl MediaJobs for PgStore {
    async fn handoff(&self, _cmd: AcceptedJob) -> Result<JobRef, JobError> {
        todo!()
    }
}
