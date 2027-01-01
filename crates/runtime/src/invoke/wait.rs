use super::*;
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

impl gateway::invoke::admission::Admission for Call {
    type Error = DeliveryError;
    type Room = storage::RedisWaitRoom;

    fn plan(&self) -> &Plan {
        &self.plan
    }

    fn deadline(&self) -> std::time::Instant {
        (self.started + Duration::from_secs(40)).into()
    }

    fn room(&self) -> &Self::Room {
        &self.execution.waiting
    }

    async fn inspect(&self, account: AccountId) -> Result<(), DeliveryError> {
        crate::moderation::inspect(
            &self.execution.inspection,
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
            || self.execution.shutdown.is_cancelled()
            || Instant::now() >= deadline
        {
            return Err(Error::Timeout.into());
        }
        let lane = self.execution.lanes.for_account(account).await;
        let _queued = tokio::select! {
            biased;
            _=self.output.closed()=>return Err(Error::Timeout.into()),
            _=self.execution.shutdown.cancelled()=>return Err(Error::Unavailable.into()),
            _=sleep_until(deadline)=>return Err(Error::Capacity.into()),
            permit=lane.acquire()=>permit.map_err(|_|Error::Unavailable)?,
        };
        let mut timing =
            (self.timing.is_some() && cmd.previous.is_none()).then(AdmissionTiming::default);
        let start = self
            .execution
            .admission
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
                _=self.output.closed()=>return Err(Error::Timeout.into()),
                _=self.execution.shutdown.cancelled()=>return Err(Error::Unavailable.into()),
                _=sleep_until(deadline)=>return Err(Error::Capacity.into()),
                _=sleep_until((*next_renew).into()),if previous.is_some()=>{
                    if let Some(lease)=previous{
                        self.execution.leases.renew(lease).await.map_err(Error::from)?;
                        *next_renew=std::time::Instant::now()+Duration::from_secs(10);
                    }
                }
                event=self.room().wait(ticket, until)=>{ event?; return Ok(()); },
            }
        }
    }
    async fn wake(&self, account: AccountId) {
        self.execution.waiting.wake(account.get()).await;
    }
}
