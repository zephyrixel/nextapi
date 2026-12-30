//! The consumer of execution rights. A retry is only legal before binding
//! output, on explicit proof of non-execution and with the original budget.
pub mod execution;
use core_types::{AccountId, CallId, GrantId, GroupId, UserId};
pub use execution::Runtime;
use inference::chat::Chat;
pub use inference::chat::{Proof, ServiceTier, Usage};

#[derive(Debug)]
pub struct Invocation {
    pub id: CallId,
    pub user: UserId,
    pub grant: GrantId,
    pub group: GroupId,
    pub revision: i64,
}

pub struct Plan {
    pub platform: String,
    pub turn_digest: Option<Vec<u8>>,
    pub invocation: Invocation,
    pub model: String,
    pub stream: bool,
    pub price: i64,
    pub route: i64,
    pub revision: i64,
    pub excluded: Vec<i64>,
    pub candidates: Vec<AccountId>,
    pub authorizations: std::collections::BTreeMap<AccountId, i64>,
    pub bound: u32,
    pub dimension: &'static str,
}

impl Plan {
    pub fn candidate(&self, previous: Option<Lease>) -> Option<AccountId> {
        self.candidates
            .get(usize::from(previous.is_some()))
            .copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lease {
    pub call: CallId,
    pub generation: i64,
    pub account: AccountId,
}

// Intentionally non-Clone. Only constructed when an intent commit was acknowledged.
pub struct Permit(Lease, std::time::Instant);
impl Permit {
    pub fn committed(lease: Lease, checked: std::time::Instant) -> Self {
        Self(lease, checked)
    }
    pub fn checked(&self) -> std::time::Instant {
        self.1
    }
    pub fn lease(&self) -> Lease {
        self.0
    }
    pub fn consume(self) -> AccountId {
        self.0.account
    }
}
pub enum Start {
    Granted(Permit),
    Full { resource: i64, retry_ms: u64 },
}

#[derive(Clone, Copy, Debug)]
pub struct Finish {
    pub lease: Lease,
    pub proof: Proof,
    pub cause: &'static str,
}

pub fn moderate(chat: &Chat) -> bool {
    // The local test policy refuses control characters outside normal whitespace.
    !chat
        .messages
        .iter()
        .filter_map(|m| m.content())
        .any(|content| {
            content
                .chars()
                .any(|c| c.is_control() && !c.is_whitespace())
        })
}

pub fn retry(proof: Proof, bound: bool, ordinal: i64, candidates: usize) -> bool {
    proof == Proof::Rejected && !bound && ordinal == 1 && candidates > 1
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_replay_ambiguous_or_visible_output() {
        for proof in [
            Proof::Unknown,
            Proof::Complete(Usage {
                cached_input: None,
                tier: None,
                total: 1,
                input: None,
            }),
            Proof::NotSent,
        ] {
            assert!(!retry(proof, false, 1, 2));
        }
        assert!(retry(Proof::Rejected, false, 1, 2));
        assert!(!retry(Proof::Rejected, true, 1, 2));
        assert!(!retry(Proof::Rejected, false, 2, 3));
    }
}
