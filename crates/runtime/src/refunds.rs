use access::Actor;
use application::write::WriteMeta;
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
        if let Some(rails) = &self.rails {
            let _ = ProcessRefund::execute(&self.store, rails, action).await;
        }
    }

    pub async fn maintain(self, shutdown: CancellationToken) {
        let mut tick = interval(Duration::from_secs(45));
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => return,
                _ = tick.tick() => {}
            }
            if let Ok(ids) = self.store.pending_external_refunds().await {
                for action in ids {
                    if shutdown.is_cancelled() {
                        return;
                    }
                    self.execute(action).await;
                }
            }
        }
    }
}

impl application::checkout::ApproveRefund for Refunds {
    async fn approve(
        &self,
        actor: &Actor,
        write: WriteMeta,
        approval: Approval,
    ) -> Result<RefundId, application::write::Failure> {
        let (action, fresh) = self.store.approve(actor, write, approval).await?;
        if fresh && self.rails.is_some() {
            let driver = self.clone();
            self.tasks
                .spawn(async move { driver.execute(action).await });
        }
        Ok(action)
    }
}
