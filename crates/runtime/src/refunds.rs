use application::write::AuthenticatedWrite;
use commerce::{Approval, ProcessRefund};
use core_types::RefundId;
use std::sync::Arc;
use storage::PgRefunds;
use tokio::time::{Duration, MissedTickBehavior, interval};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

#[derive(Clone)]
pub struct Refunds {
    store: PgRefunds,
    rails: Option<Arc<[payments::Rail]>>,
    tasks: TaskTracker,
}

impl Refunds {
    pub fn new(store: PgRefunds, rails: Option<Arc<[payments::Rail]>>, tasks: TaskTracker) -> Self {
        Self {
            store,
            rails,
            tasks,
        }
    }

    async fn execute(&self, action: RefundId) {
        if let Some(rails) = &self.rails
            && let Err(error) = ProcessRefund::execute(&self.store, rails, action).await
        {
            eprintln!("refund {} awaiting recovery: {error}", action.get());
        }
    }

    pub async fn maintain(self, shutdown: CancellationToken) {
        if self.rails.is_none() {
            return;
        }
        let mut tick = interval(Duration::from_secs(45));
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _ = shutdown.cancelled() => return,
                _ = tick.tick() => {}
            }
            match self.store.pending_external_refunds().await {
                Ok(ids) => {
                    for action in ids {
                        if shutdown.is_cancelled() {
                            return;
                        }
                        self.execute(action).await;
                    }
                }
                Err(error) => eprintln!("refund queue read failed: {error}"),
            }
        }
    }

    pub async fn approve(
        self,
        (write, approval): (AuthenticatedWrite, Approval),
    ) -> Result<RefundId, application::write::Failure> {
        let (action, fresh) = self.store.approve(write, approval).await?;
        if fresh && self.rails.is_some() {
            self.tasks
                .clone()
                .spawn(async move { self.execute(action).await });
        }
        Ok(action)
    }
}
