use crate::Delivery;
use crate::chat::{Finish, Lease, Proof, Usage};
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

/// Stages of the in-memory command, never decoded from a calls row.
pub enum CallPhase {
    Parsed,
    Authorized,
    Planned,
    Admitted,
    Rejected,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallState {
    Waiting,
    Running,
    Review,
    Settled,
    Released,
}

impl std::str::FromStr for CallState {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "waiting" => Ok(Self::Waiting),
            "running" => Ok(Self::Running),
            "review" => Ok(Self::Review),
            "settled" => Ok(Self::Settled),
            "released" => Ok(Self::Released),
            _ => Err(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinishSource {
    Attempt,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinishAction {
    Settle(Usage),
    Release,
    Review,
    Replay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionError {
    Stale,
    Conflict,
}

impl CallState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Running => "running",
            Self::Review => "review",
            Self::Settled => "settled",
            Self::Released => "released",
        }
    }

    pub fn expiry_proof(self) -> Option<Proof> {
        match self {
            Self::Waiting => Some(Proof::Rejected),
            Self::Running => Some(Proof::Unknown),
            Self::Review | Self::Settled | Self::Released => None,
        }
    }

    /// An attempt can replay durable evidence. A fresh review command can
    /// only decide an open review. Its own retries use the command receipt.
    pub fn finish(
        self,
        current: Lease,
        bound: bool,
        evidence: Option<Usage>,
        cmd: Finish,
        source: FinishSource,
    ) -> Result<FinishAction, TransitionError> {
        use FinishSource::{Attempt, Manual};
        use Proof::{Complete, NotSent, Rejected, Unknown};

        if current != cmd.lease {
            return Err(TransitionError::Stale);
        }
        match (self, source, cmd.proof) {
            (Self::Settled, Attempt, Complete(usage)) if evidence == Some(usage) => {
                Ok(FinishAction::Replay)
            }
            (Self::Released, Attempt, NotSent | Rejected) | (Self::Review, Attempt, Unknown) => {
                Ok(FinishAction::Replay)
            }
            (Self::Running, Attempt, Complete(usage)) | (Self::Review, Manual, Complete(usage)) => {
                Ok(FinishAction::Settle(usage))
            }
            (Self::Waiting | Self::Running, Attempt, NotSent | Rejected)
            | (Self::Review, Manual, Rejected)
                if !bound =>
            {
                Ok(FinishAction::Release)
            }
            (Self::Running, Attempt, Unknown) => Ok(FinishAction::Review),
            _ => Err(TransitionError::Conflict),
        }
    }
}

pub struct Call {
    pub id: CallId,
    pub grant: Grant,
    pub operation: OperationKind,
    pub quote: Quote,
    pub deadline: InstantUtc,
    pub phase: CallPhase,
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

#[cfg(test)]
mod tests;
