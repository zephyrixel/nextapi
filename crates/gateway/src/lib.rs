//! Call orchestration contracts. A call can own more than one attempt, but one output source.
pub mod attempt;
pub mod finish;
pub mod jobs;
pub mod leases;
pub mod meter;
pub mod plan;
pub mod relay;
pub mod rpm;
pub mod runs;
pub use attempt::*;
pub use finish::*;
pub use jobs::*;
pub use leases::*;
pub use meter::*;
pub use plan::*;
pub use relay::*;
pub use rpm::*;
pub use runs::*;

use access::Principal;
use inference::{Connector, Input};
use pool::{CatalogStore, WaitRoom};
use std::time::Instant;

pub trait Clock: Send + Sync {
    fn utc(&self) -> core_types::InstantUtc;
    fn monotonic(&self) -> Instant;
}

pub trait Cancel: Send + Sync {
    fn cancelled(&self) -> impl Future<Output = ()> + Send;
}

pub struct Executor<C, R, W, D, M, T> {
    pub principal: Principal,
    pub clock: T,
    pub connector: C,
    pub runs: R,
    pub waiting: W,
    pub catalog: D,
    pub moderation: M,
    pub deadline: Instant,
}

impl<C: Connector, R: Runs + MediaJobs, W: WaitRoom, D: CatalogStore, M: Moderation, T: Clock>
    Executor<C, R, W, D, M, T>
{
    pub async fn run(&self, _input: Input, _sink: impl Sink, _cancel: impl Cancel) -> Outcome {
        todo!()
    }
}
pub mod chat;
