use super::*;
use gateway::invoke::admission::{ADMISSION_TIMEOUT, RENEW_INTERVAL};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::Semaphore;
use tokio::time::sleep_until;

// Local backpressure only. One writer and one revalidation can be in
// progress per account and replica. PostgreSQL still grants every slot.
#[derive(Clone, Default)]
pub struct AdmissionLanes(Arc<tokio::sync::Mutex<HashMap<AccountId, Arc<Semaphore>>>>);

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
    // Both queues honor the same deadline. A closed client or shutdown
    // takes precedence when a permit or wake-up is simultaneously ready.
    async fn interrupted(&self, deadline: Instant) -> Error {
        tokio::select! {
            biased;
            _ = self.output.closed() => Error::Timeout,
            _ = self.admission.shutdown.cancelled() => Error::Unavailable,
            _ = sleep_until(deadline) => Error::Capacity,
        }
    }
}

impl gateway::invoke::admission::Admission for Call {
    type Error = DeliveryError;
    type Room = storage::RedisWaitRoom;

    fn plan(&self) -> &Plan {
        &self.plan
    }

    fn deadline(&self) -> std::time::Instant {
        (self.started + ADMISSION_TIMEOUT).into()
    }

    fn room(&self) -> &Self::Room {
        &self.admission.waiting
    }

    async fn inspect(&self, account: AccountId) -> Result<(), DeliveryError> {
        crate::moderation::inspect(
            &self.admission.inspection,
            self.plan.invocation(),
            self.plan.affinity(),
            Some(account.get()),
            crate::moderation::Material::Prompt(&self.input),
        )
        .await
        .map_err(Into::into)
    }

    async fn admit(&self, cmd: Admit<'_>, account: AccountId) -> Result<Start, DeliveryError> {
        let deadline = self.deadline().into();
        if self.output.is_closed()
            || self.admission.shutdown.is_cancelled()
            || Instant::now() >= deadline
        {
            return Err(Error::Timeout.into());
        }
        let lane = self.admission.lanes.for_account(account).await;
        let _queued = tokio::select! {
            biased;
            error = self.interrupted(deadline) => return Err(error.into()),
            permit=lane.acquire()=>permit.map_err(|_|Error::Unavailable)?,
        };
        let mut timing =
            (self.timing.is_some() && cmd.previous.is_none()).then(AdmissionTiming::default);
        let start = self
            .admission
            .store
            .admit(cmd, timing.as_mut())
            .await
            .map_err(Error::from)?;
        if matches!(start, Start::Granted(_))
            && let Some(t) = &self.timing
        {
            if let Some(points) = timing {
                let _ = t.admission.set(points);
            }
            t.admitted.get_or_init(Instant::now);
        }
        Ok(start)
    }

    async fn wait(
        &self,
        ticket: &mut <storage::RedisWaitRoom as WaitRoom>::Ticket,
        until: std::time::Instant,
        previous: Option<Lease>,
        next_renew: &mut std::time::Instant,
    ) -> Result<(), DeliveryError> {
        let deadline = self.deadline().into();
        loop {
            tokio::select! {
                biased;
                error = self.interrupted(deadline) => return Err(error.into()),
                _=sleep_until((*next_renew).into()),if previous.is_some()=>{
                    if let Some(lease)=previous{
                        self.admission.leases.renew(lease).await.map_err(Error::from)?;
                        *next_renew=std::time::Instant::now()+RENEW_INTERVAL;
                    }
                }
                event=self.room().wait(ticket, until)=>{ event?; return Ok(()); },
            }
        }
    }
    async fn wake(&self, account: AccountId) {
        self.admission.waiting.wake(account.get()).await;
    }
}
