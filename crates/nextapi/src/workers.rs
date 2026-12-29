use std::sync::Arc;
use std::time::{Duration, Instant};
use storage::{PgStore, RedisWaitRoom, pg::work::Queue};

pub struct Handles {
    pub store: Arc<PgStore>,
    pub waiting: Arc<RedisWaitRoom>,
    pub objects: Option<Arc<storage::objects::ObjectStore>>,
}

pub struct WorkerBudget {
    pub queue: Queue,
    pub concurrency: usize,
    pub batch_size: u32,
    pub timeout: Duration,
}

pub struct Budgets {
    pub queues: Vec<WorkerBudget>,
    pub renew_before: Duration,
    pub finish_timeout: Duration,
}

pub enum DrainPhase {
    StopAdmission,
    StopClaims,
    NotifyStreams,
    Settle,
    Handoff,
    StopRenewal,
    ClosePools,
}

pub struct DrainReport {
    pub unfinished_calls: Vec<core_types::CallId>,
    pub pending_work: u64,
    pub oldest: Option<Duration>,
}

#[allow(dead_code)]
pub struct Supervisor {
    tasks: tokio::task::JoinSet<()>,
    phase: DrainPhase,
}

pub fn start(_handles: Handles, _budgets: Budgets) -> Supervisor {
    todo!()
}

impl Supervisor {
    pub async fn drain(self, _deadline: Instant) -> DrainReport {
        todo!()
    }
}
