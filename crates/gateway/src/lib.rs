//! Call orchestration contracts. A call can own more than one attempt, but one output source.
pub mod meter;
pub mod plan;
pub mod relay;
pub mod rpm;
pub use meter::*;
pub use plan::*;
pub use relay::*;
pub use rpm::*;

// The production call loop depends only on chat::Runtime. Policy checks,
// sinks and durable job ownership have separate lifetimes.
pub mod chat;
pub mod invoke;
pub use invoke::Invoke;

use std::time::Instant;

pub trait Clock: Send + Sync {
    fn utc(&self) -> core_types::InstantUtc;
    fn monotonic(&self) -> Instant;
}

pub mod media;
pub use media::{AcceptedJob, MediaJobs};

pub mod moderation;
pub use moderation::ModerationDecision;
