use super::{Failure, Rejection};
use crate::call::{Admit, Finish, Lease, Permit, Plan, Proof, Start, Usage};
use core_types::AccountId;
use pool::{WaitError, WaitPlan, WaitRoom};
use std::time::{Duration, Instant};

/// Waiting and the final check before sending share one budget. Renewal
/// starts from the pre-lock sample, with a margin before database expiry.
pub const ADMISSION_TIMEOUT: Duration = Duration::from_secs(40);
pub const RENEW_INTERVAL: Duration = Duration::from_secs(10);
pub const LEASE_DEADLINE: Duration = Duration::from_secs(27);

/// Final bytes stay with the supervisor until the original quote is settled.
pub enum Outcome<E> {
    Complete {
        usage: Usage,
        terminal: Vec<u8>,
    },
    Interrupted {
        proof: Proof,
        bound: bool,
        cause: &'static str,
        error: E,
    },
}

pub trait Admission: Sync {
    type Error: From<Rejection> + From<WaitError> + Send;
    type Room: WaitRoom;

    fn plan(&self) -> &Plan;
    fn deadline(&self) -> Instant;
    fn room(&self) -> &Self::Room;
    fn inspect(&self, account: AccountId) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn admit(
        &self,
        cmd: Admit<'_>,
        account: AccountId,
    ) -> impl Future<Output = Result<Start, Self::Error>> + Send;
    fn wait(
        &self,
        ticket: &mut <Self::Room as WaitRoom>::Ticket,
        until: Instant,
        previous: Option<Lease>,
        renew: &mut Instant,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn wake(&self, account: AccountId) -> impl Future<Output = ()> + Send;
}

pub enum CommitError<E> {
    Unknown(E),
    Failed(E),
}

pub trait Runtime: Admission {
    fn refusal(&self) -> impl Future<Output = ()> + Send;
    fn record_retry(&self, lease: Lease, cause: &'static str) -> impl Future<Output = ()> + Send;
    fn finish(
        &self,
        cmd: Finish,
    ) -> impl Future<Output = Result<(), CommitError<Self::Error>>> + Send;
    fn after_commit(
        &self,
        lease: Lease,
        terminal: Option<Vec<u8>>,
    ) -> impl Future<Output = ()> + Send;
}

pub(crate) async fn start<R: Admission>(
    runtime: &R,
    previous: Option<Lease>,
) -> Result<Permit, Failure<R::Error>> {
    let plan = runtime.plan();
    let account = plan
        .candidate(previous)
        .ok_or_else(|| Failure::Admission(Rejection::Unsatisfied.into()))?;
    runtime.inspect(account).await.map_err(Failure::Content)?;
    acquire(runtime, account, previous)
        .await
        .map_err(Failure::Admission)
}

async fn acquire<R: Admission>(
    runtime: &R,
    account: AccountId,
    previous: Option<Lease>,
) -> Result<Permit, R::Error> {
    let plan = runtime.plan();
    let admit = || runtime.admit(plan.attempt(previous), account);
    let mut result = admit().await?;
    if let Some(old) = previous {
        runtime.wake(old.account).await;
    }
    let room = runtime.room();
    let mut renew = Instant::now() + RENEW_INTERVAL;
    loop {
        let capacity = match result {
            Start::Granted(permit) => return Ok(permit),
            Start::Full { resource, .. } => resource,
        };
        let mut ticket = room
            .join(WaitPlan {
                call: plan.invocation().id,
                capacity,
                deadline: runtime.deadline(),
            })
            .await?;
        // Register before rechecking so a release cannot be missed. A wake
        // only authorizes another admission check, never an upstream send.
        let retry = async {
            loop {
                match admit().await? {
                    Start::Full { resource, retry_ms } if resource == capacity => {
                        let until = Instant::now() + Duration::from_millis(retry_ms);
                        runtime
                            .wait(&mut ticket, until, previous, &mut renew)
                            .await?;
                    }
                    result => return Ok::<_, R::Error>(result),
                }
            }
        }
        .await;
        room.leave(ticket).await;
        result = retry?;
    }
}
