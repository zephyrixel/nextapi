use super::{Finish, Lease, Proof, Usage};
use ledger::MeterSpec;

pub enum Recovery {
    CheckImage,
    CheckRetention,
    CheckReviewHold,
    Finish(Proof),
    Idle,
}

pub enum CacheChange {
    Unlock,
    Retire,
}

impl FinishAction {
    /// A manual confirmation supplies no new remote expiry for a cached
    /// object. Retiring it prevents reuse of an unverified binding.
    pub fn cache_change(self, meter: MeterSpec, source: FinishSource) -> Option<CacheChange> {
        match (meter, self, source) {
            (MeterSpec::CACHE, Self::Release, _) => Some(CacheChange::Unlock),
            (MeterSpec::CACHE, Self::Settle(_), FinishSource::Manual) => Some(CacheChange::Retire),
            _ => None,
        }
    }

    pub fn binds_output(self, meter: MeterSpec, source: FinishSource) -> bool {
        matches!(self, Self::Settle(_))
            && source == FinishSource::Attempt
            && meter != MeterSpec::IMAGES
    }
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

    /// The call deadline, image retention and review hold are independent.
    pub fn recovery(self, meter: MeterSpec, expired: bool) -> Recovery {
        match (self, meter) {
            (Self::Running, MeterSpec::IMAGES) => Recovery::CheckImage,
            (Self::Settled, MeterSpec::IMAGES) => Recovery::CheckRetention,
            (Self::Review, _) => Recovery::CheckReviewHold,
            _ if expired => self.expiry_proof().map_or(Recovery::Idle, Recovery::Finish),
            _ => Recovery::Idle,
        }
    }

    fn expiry_proof(self) -> Option<Proof> {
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

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
