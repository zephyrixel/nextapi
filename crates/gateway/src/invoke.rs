//! One authenticated invocation, from a parsed request to committed delivery.
mod planning;
pub mod relay;

pub mod admission;
use crate::call::{Finish, Invocation, Permit, Plan, Proof};
use admission::{CommitError, Outcome, Runtime, start};
use core_types::CallId;
pub use planning::{Binding, Catalog, Input, Planner, Route, SelectionContext, Targets};

pub fn require_provider_policy(
    intent: &inference::intent::Intent,
    configured: bool,
) -> Result<(), Rejection> {
    if intent.requires_beta() && !configured {
        return Err(Rejection::Unsatisfied);
    }
    Ok(())
}

pub struct Invoke {
    pub invocation: Invocation,
    pub previous: Option<CallId>,
    pub affinity: Option<Vec<u8>>,
    pub turn: Option<Vec<u8>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Rejection {
    InvalidInput,
    Forbidden,
    Unsatisfied,
    Capacity,
    Upstream,
}

/// Selection failures can be exposed by a different rule than admission failures.
pub enum Failure<E> {
    Selection(E),
    Admission(E),
    Content(E),
    Relay(&'static str, E),
}

impl Invoke {
    pub async fn run<P, R>(
        self,
        mut request: P,
        runtime: impl FnOnce(P, Plan, Targets<P::Target>) -> R,
        relay: impl AsyncFn(&R, Permit) -> Outcome<R::Error>,
    ) -> Result<(), Failure<R::Error>>
    where
        P: Planner,
        R: Runtime<Error: From<P::Error>>,
    {
        let selected = self
            .candidates(&mut request)
            .await
            .map_err(|e| Failure::Selection(e.into()))?;
        self.restore(&mut request, &selected)
            .await
            .map_err(|e| Failure::Admission(e.into()))?;
        let (targets, bound) =
            planning::prepare(&request, &selected).map_err(|e| Failure::Admission(e.into()))?;
        let plan = selected
            .catalog
            .into_plan(self.invocation, request.input().stream, bound, self.turn)
            .map_err(|e| Failure::Admission(P::Error::from(e).into()))?
            .with_affinity(self.affinity);
        let call = runtime(request, plan, targets);
        let mut permit = start(&call, None).await?;
        loop {
            let lease = permit.lease();
            let (proof, cause, result) = match relay(&call, permit).await {
                Outcome::Complete { usage, terminal } => {
                    (Proof::Complete(usage), "metered", Ok(terminal))
                }
                Outcome::Interrupted {
                    proof,
                    bound,
                    cause,
                    error,
                } => {
                    if cause == "content" {
                        call.refusal().await;
                    }
                    let failure = if retry(
                        proof,
                        bound,
                        lease.generation,
                        call.plan().candidate_count(),
                        cause,
                    ) {
                        call.record_retry(lease, cause).await;
                        match start(&call, Some(lease)).await {
                            Ok(next) => {
                                permit = next;
                                continue;
                            }
                            // A committed switch fences the old generation at finish.
                            Err(failure) => failure,
                        }
                    } else {
                        Failure::Relay(cause, error)
                    };
                    (proof, cause, Err(failure))
                }
            };
            let cmd = Finish {
                lease,
                proof,
                cause,
            };
            // Only settlement can replay an unknown commit, with the same evidence.
            let settled = match call.finish(cmd).await {
                Err(CommitError::Unknown(_)) => call.finish(cmd).await,
                result => result,
            };
            if let Err(CommitError::Unknown(error) | CommitError::Failed(error)) = settled {
                return Err(Failure::Admission(error));
            }
            let (terminal, result) = match result {
                Ok(bytes) => (Some(bytes), Ok(())),
                Err(error) => (None, Err(error)),
            };
            call.after_commit(lease, terminal).await;
            return result;
        }
    }
}

pub fn retry(proof: Proof, bound: bool, ordinal: i64, candidates: usize, cause: &str) -> bool {
    proof == Proof::Rejected
        && !bound
        && ordinal == 1
        && candidates > 1
        && !matches!(cause, "content" | "media_rejected")
}

pub const HISTORY_LIMIT: usize = 1024 * 1024;

pub struct PublicRule {
    pub cause: String,
    pub public_status: i32,
    pub retry_seconds: Option<i32>,
}

pub fn valid_public_rules(rules: &[PublicRule]) -> bool {
    let mut causes = std::collections::BTreeSet::new();
    rules.len() <= PUBLIC_CAUSES.len()
        && rules.iter().all(|rule| {
            causes.insert(&rule.cause)
                && valid_public_rule(&rule.cause, rule.public_status, rule.retry_seconds)
        })
}

pub const PUBLIC_CAUSES: [&str; 8] = [
    "no_candidate",
    "model_permission",
    "authorization",
    "upstream_limit",
    "deadline",
    "unavailable",
    "connect",
    "open",
];

pub fn valid_public_rule(cause: &str, status: i32, retry: Option<i32>) -> bool {
    PUBLIC_CAUSES.contains(&cause)
        && delivery::configured_status(status).is_some()
        && retry.is_none_or(|seconds| delivery::retry_seconds(status, seconds).is_some())
}

pub fn relay_error_cause(cause: &str) -> &str {
    if cause == "content" || PUBLIC_CAUSES[1..].contains(&cause) {
        cause
    } else {
        "delivery"
    }
}

pub mod objects;
pub mod registration;

pub mod evidence;

pub mod delivery;

pub mod entry;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::Usage;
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
