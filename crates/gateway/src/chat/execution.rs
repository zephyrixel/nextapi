use super::*;

/// Final bytes stay with the supervisor until the original quote is settled.
pub enum Outcome<E> {
    Complete {
        usage: Usage,
        terminal: Vec<u8>,
    },
    Interrupted {
        proof: Proof,
        bound: bool,
        cause: &'static str,
        error: E,
    },
}

pub trait Runtime: Sync {
    type Error: Send;
    fn start(
        &self,
        previous: Option<Lease>,
    ) -> impl Future<Output = Result<Permit, Self::Error>> + Send;
    fn relay(&self, permit: Permit) -> impl Future<Output = Outcome<Self::Error>> + Send;
    fn finish(&self, cmd: Finish) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn after_commit(
        &self,
        lease: Lease,
        terminal: Option<Vec<u8>>,
    ) -> impl Future<Output = ()> + Send;
}

pub async fn execute<R: Runtime>(runtime: &R, candidates: usize) -> Result<(), R::Error> {
    let mut permit = runtime.start(None).await?;
    loop {
        let lease = permit.lease();
        let (proof, bound, cause, error) = match runtime.relay(permit).await {
            Outcome::Complete { usage, terminal } => {
                runtime
                    .finish(Finish {
                        lease,
                        proof: Proof::Complete(usage),
                        cause: "metered",
                    })
                    .await?;
                runtime.after_commit(lease, Some(terminal)).await;
                return Ok(());
            }
            Outcome::Interrupted {
                proof,
                bound,
                cause,
                error,
            } => (proof, bound, cause, error),
        };
        let cmd = Finish {
            lease,
            proof,
            cause,
        };
        if cause != "content" && retry(proof, bound, lease.generation, candidates) {
            match runtime.start(Some(lease)).await {
                Ok(next) => {
                    permit = next;
                    continue;
                }
                Err(error) => {
                    // If B actually committed, the old generation is fenced.
                    runtime.finish(cmd).await?;
                    runtime.after_commit(lease, None).await;
                    return Err(error);
                }
            }
        }
        runtime.finish(cmd).await?;
        runtime.after_commit(lease, None).await;
        return Err(error);
    }
}
