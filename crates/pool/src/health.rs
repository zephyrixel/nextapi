use core_types::{AccountId, InstantUtc};
pub enum HealthScope {
    Account(AccountId),
    Model(AccountId, String),
    Proxy(u64),
}

pub enum Cause {
    RateLimit,
    Identity,
    Unreachable,
    Exhausted,
    Disabled,
}

pub enum Recovery {
    After(InstantUtc),
    Probe,
    Manual,
}

pub struct Health {
    pub scope: HealthScope,
    pub reason: Cause,
    pub observed_at: InstantUtc,
    pub recovery: Recovery,
}
