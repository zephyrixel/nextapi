//! The consumer of execution rights. A retry is only legal before binding
//! output, on explicit proof of non-execution and with the original budget.
pub mod execution;
use core_types::{AccountId, CallId, GrantId, GroupId, PriceId, RouteId, UserId};
pub use execution::Runtime;
pub use inference::chat::{Proof, ServiceTier, Usage};

pub use inference::Platform;
use pool::selection::Selection;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct Invocation {
    pub id: CallId,
    pub user: UserId,
    pub grant: GrantId,
    pub dedicated: bool,
    pub group: GroupId,
    pub revision: i64,
}

/// The database price reference is not a monetary amount. Admission resolves
/// the frozen row and computes an Amount with its exact tariff.
pub struct Route {
    pub platform: Platform,
    pub model: String,
    pub price_id: PriceId,
    pub route_id: RouteId,
    pub revision: i64,
    pub dimension: ledger::Dimension,
}

#[derive(getset::Getters, getset::CopyGetters)]
pub struct Plan {
    #[getset(get = "pub")]
    invocation: Invocation,
    #[getset(get = "pub")]
    route: Route,
    #[getset(get_copy = "pub")]
    stream: bool,
    #[getset(get_copy = "pub")]
    bound: u32,
    #[getset(get = "pub")]
    turn_digest: Option<Vec<u8>>,
    affinity: Option<Vec<u8>>,
    selection: Selection,
    authorizations: BTreeMap<AccountId, i64>,
}

impl Plan {
    pub fn new(
        invocation: Invocation,
        route: Route,
        stream: bool,
        bound: u32,
        turn_digest: Option<Vec<u8>>,
        selection: Selection,
        authorizations: BTreeMap<AccountId, i64>,
    ) -> Option<Self> {
        if bound == 0
            || selection.candidates.is_empty()
            || !matches!(
                route.dimension,
                ledger::Dimension::TotalTokens
                    | ledger::Dimension::ImageCount
                    | ledger::Dimension::CacheStorage
                    | ledger::Dimension::SearchSuccess
                    | ledger::Dimension::Speech
                    | ledger::Dimension::Audio
                    | ledger::Dimension::RealtimeAudio
                    | ledger::Dimension::VideoDuration
                    | ledger::Dimension::Video { .. }
                    | ledger::Dimension::VideoTokens
                    | ledger::Dimension::Realtime
            )
            || (!matches!(route.platform, Platform::Compatible | Platform::Simulated)
                && selection
                    .candidates
                    .iter()
                    .any(|a| !authorizations.contains_key(a)))
        {
            return None;
        }
        Some(Self {
            invocation,
            route,
            stream,
            bound,
            turn_digest,
            affinity: None,
            selection,
            authorizations,
        })
    }

    pub fn set_image_id(&mut self, id: CallId) -> bool {
        if self.route.dimension != ledger::Dimension::ImageCount {
            return false;
        }
        self.invocation.id = id;
        true
    }

    pub fn with_affinity(mut self, affinity: Option<Vec<u8>>) -> Self {
        self.affinity = affinity;
        self
    }
    pub fn affinity(&self) -> Option<&[u8]> {
        self.affinity.as_deref()
    }

    pub fn candidate(&self, previous: Option<Lease>) -> Option<AccountId> {
        self.selection
            .candidates
            .get(usize::from(previous.is_some()))
            .copied()
    }

    pub fn candidate_count(&self) -> usize {
        self.selection.candidates.len()
    }

    pub fn excluded(&self) -> &[AccountId] {
        &self.selection.excluded
    }

    pub fn authorization(&self, account: AccountId) -> Option<i64> {
        self.authorizations.get(&account).copied()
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

pub fn retry(proof: Proof, bound: bool, ordinal: i64, candidates: usize, cause: &str) -> bool {
    proof == Proof::Rejected
        && !bound
        && ordinal == 1
        && candidates > 1
        && !matches!(cause, "content" | "media_rejected")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_replay_ambiguous_or_visible_output() {
        for proof in [
            Proof::Unknown,
            Proof::Complete(Usage {
                cache_written: None,
                cached_input: None,
                tier: None,
                total: 1,
                input: None,
            }),
            Proof::NotSent,
        ] {
            assert!(!retry(proof, false, 1, 2, "authorization"));
        }
        assert!(retry(Proof::Rejected, false, 1, 2, "authorization"));
        for cause in ["content", "media_rejected"] {
            assert!(!retry(Proof::Rejected, false, 1, 2, cause));
        }
        assert!(!retry(Proof::Rejected, true, 1, 2, "authorization"));
        assert!(!retry(Proof::Rejected, false, 2, 3, "authorization"));
    }
}
