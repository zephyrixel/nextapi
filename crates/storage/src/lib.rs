//! Persistence adapters and scoped read models. Database row mappings stay private.
pub mod migration;
mod pg;
mod redis;

pub use pg::*;
pub use redis::RedisWaitRoom;
