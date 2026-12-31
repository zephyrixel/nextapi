//! One authenticated invocation, from a parsed request to committed delivery.
mod planning;
pub mod relay;

use crate::chat::{
    Finish, Invocation, Permit, Plan, Proof, Runtime,
    execution::{CommitError, Outcome, start},
    retry,
};
use core_types::CallId;
pub use planning::{Binding, Catalog, Input, Planner, Route, Targets};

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
