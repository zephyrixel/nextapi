use crate::write::Failure;
use gateway::invoke::entry::Source;

pub struct Cached {
    pub call: core_types::CallId,
    pub model: String,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub tokens: Option<i64>,
}

pub type Usage = (
    gateway::usage::GrantUsage,
    ledger::pricing::tariff::Tariff,
    String,
);

pub struct Start<I> {
    pub command: gateway::Invoke,
    pub input: I,
    pub fallback: Option<Result<Source, Failure>>,
    pub diagnostics: bool,
}
