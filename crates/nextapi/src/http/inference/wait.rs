use super::*;
use core_types::AccountId;
use gateway::chat::Start;
use pool::{WaitError, WaitPlan, WaitRoom};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::Semaphore;
use tokio::time::sleep_until;

// Local backpressure only. One writer and one revalidation can be in
// progress per account and replica. PostgreSQL still grants every slot.
#[derive(Default)]
pub(crate) struct AdmissionLanes(tokio::sync::Mutex<HashMap<AccountId, Arc<Semaphore>>>);

impl AdmissionLanes {
    async fn for_account(&self, id: AccountId) -> Arc<Semaphore> {
        self.0
            .lock()
            .await
            .entry(id)
            .or_insert_with(|| Arc::new(Semaphore::new(2)))
            .clone()
    }
}

impl Call {
    async fn admit(&self, previous: Option<Lease>, deadline: Instant) -> Result<Start> {
        let account = self
            .plan
            .candidate(previous)
            .ok_or(ErrorCode::Unsatisfied)?;
        let lane = self.app.lanes.for_account(account).await;
        let _queued = tokio::select! {
            biased;
            _=self.output.closed()=>return Err(ErrorCode::Timeout),
            _=self.app.shutdown.cancelled()=>return Err(ErrorCode::Unavailable),
            _=sleep_until(deadline)=>return Err(ErrorCode::Capacity),
            permit=lane.acquire()=>permit.map_err(|_|ErrorCode::Unavailable)?,
        };
        let trace = self.timing.as_ref().filter(|_| previous.is_none());
        let mut timing = trace.map(|_| AdmissionTiming::default());
        let start = self
            .app
            .admission
            .admit(self.plan.attempt(previous), timing.as_mut())
            .await?;
        if matches!(start, Start::Granted(_))
            && let (Some(t), Some(points)) = (trace, timing)
        {
            let _ = t.admission.set(points);
        }
        Ok(start)
    }
    pub(super) async fn acquire(&self, previous: Option<Lease>) -> Result<Permit> {
        let deadline = self.started + Duration::from_secs(40);
        if self.output.is_closed() || self.app.shutdown.is_cancelled() || Instant::now() >= deadline
        {
            return Err(ErrorCode::Timeout);
        }
        let mut result = self.admit(previous, deadline).await?;
        if let Some(old) = previous {
            self.app.waiting.wake(old.account.get()).await
        }
        let room = &self.app.waiting;
        let mut next_renew = Instant::now() + Duration::from_secs(10);
        loop {
            let capacity = match result {
                Start::Granted(permit) => return Ok(permit),
                Start::Full { resource, .. } => resource,
            };
            let plan = WaitPlan {
                call: self.plan.invocation().id,
                capacity,
                deadline: deadline.into(),
            };
            let mut ticket = room.join(plan).await?;
            let retry = self
                .queued(room, &mut ticket, plan, previous, &mut next_renew)
                .await;
            room.leave(ticket).await;
            result = retry?;
        }
    }

    async fn queued<W: WaitRoom>(
        &self,
        room: &W,
        ticket: &mut W::Ticket,
        plan: WaitPlan,
        previous: Option<Lease>,
        next_renew: &mut Instant,
    ) -> Result<Start> {
        let deadline = plan.deadline.into();
        // Registration precedes one race-closing recheck. Subsequent checks
        // require a release signal or the next observed member expiry.
        loop {
            let retry_ms = match self.admit(previous, deadline).await? {
                Start::Full { resource, retry_ms } if resource == plan.capacity => retry_ms,
                result => return Ok(result),
            };
            let wake = Instant::now() + Duration::from_millis(retry_ms);
            loop {
                tokio::select! {
                    biased;
                    _=self.output.closed()=>return Err(ErrorCode::Timeout),
                    _=self.app.shutdown.cancelled()=>return Err(ErrorCode::Unavailable),
                    _=sleep_until(deadline)=>return Err(ErrorCode::Capacity),
                    _=sleep_until(*next_renew),if previous.is_some()=>{
                        if let Some(lease)=previous{
                            self.app.leases.renew(lease).await?;
                            *next_renew=Instant::now()+Duration::from_secs(10);
                        }
                    }
                    event=room.wait(ticket, wake.into())=>{ event?; break; },
                }
            }
        }
    }
}

impl From<WaitError> for ErrorCode {
    fn from(error: WaitError) -> Self {
        match error {
            WaitError::Full => Self::RateLimited,
            WaitError::Expired => Self::Capacity,
            WaitError::Unavailable => Self::Unavailable,
        }
    }
}
