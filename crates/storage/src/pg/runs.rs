use super::PgStore;
use gateway::{
    Admission, AdmitError, Admitted, Deadline, Finish, FinishError, LeaseError, LeaseSet, Receipt,
    Retry, RetryDecision, RetryError, Runs,
};

impl Runs for PgStore {
    async fn admit(&self, _cmd: Admission) -> Result<Admitted, AdmitError> {
        todo!()
    }

    async fn begin_retry(&self, _cmd: Retry) -> Result<RetryDecision, RetryError> {
        todo!()
    }

    async fn renew(&self, _owned: LeaseSet) -> Result<Deadline, LeaseError> {
        todo!()
    }

    async fn finish(&self, _cmd: Finish) -> Result<Receipt, FinishError> {
        todo!()
    }
}
