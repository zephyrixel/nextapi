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

// The production call loop depends only on chat::Runtime. Policy checks,
// sinks and durable job ownership have separate lifetimes.
pub mod chat;

use std::time::Instant;

pub trait Clock: Send + Sync {
    fn utc(&self) -> core_types::InstantUtc;
    fn monotonic(&self) -> Instant;
}
