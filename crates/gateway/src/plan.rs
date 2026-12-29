use crate::Delivery;
use access::{Grant, Scope};
use core_types::{CallId, InstantUtc, SettlementId};
use inference::{Input, OperationKind, Prepared};
use ledger::{CostEstimate, Quote};
use pool::Decision;

pub enum Policy {
    Observe,
    Required,
}

pub enum Verdict {
    Allow,
    Block,
    Observe,
    Indeterminate,
}

pub trait Moderation: Send + Sync {
    fn assess(
        &self,
        scope: &Scope,
        input: &Input,
        policy: Policy,
    ) -> impl Future<Output = Verdict> + Send;
}

pub enum CallState {
    Parsed,
    Authorized,
    Planned,
    Waiting,
    Admitted,
    Running,
    Settled,
    Released,
    Review,
    Rejected,
    Cancelled,
}

pub struct Call {
    pub id: CallId,
    pub grant: Grant,
    pub operation: OperationKind,
    pub quote: Quote,
    pub deadline: InstantUtc,
    pub state: CallState,
    pub delivery: Delivery,
    pub generation: u64,
}

pub struct Plan {
    pub call: Call,
    pub routing: Decision,
    pub prepared: Prepared,
    pub cost: CostEstimate,
    pub moderation_charge: Option<SettlementId>,
}

pub enum PlanError {
    Denied,
    Blocked,
    Unsupported,
    NoCandidate,
    MissingPrice,
    InsufficientMargin,
}

pub fn plan(
    _input: &Input,
    _call: Call,
    _routing: Decision,
    _moderation: Verdict,
) -> Result<Plan, PlanError> {
    todo!()
}
