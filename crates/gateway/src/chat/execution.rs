use super::*;

/// Final bytes stay with the supervisor until the original quote is settled.
pub struct Outcome {
    pub proof: Proof,
    pub bound: bool,
    pub terminal: Option<Vec<u8>>,
    pub cause: &'static str,
}

pub trait Runtime: Sync {
    type Error: Send;
    fn start(
        &self,
        previous: Option<Lease>,
    ) -> impl Future<Output = Result<Permit, Self::Error>> + Send;
    fn relay(&self, permit: Permit) -> impl Future<Output = Outcome> + Send;
    fn finish(&self, cmd: Finish) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn after_commit(
        &self,
        lease: Lease,
        terminal: Option<Vec<u8>>,
    ) -> impl Future<Output = ()> + Send;
    fn failed(&self, proof: Proof) -> Self::Error;
}

pub async fn execute<R: Runtime>(runtime: &R, candidates: usize) -> Result<(), R::Error> {
    let mut permit = runtime.start(None).await?;
    loop {
        let lease = permit.lease();
        let outcome = runtime.relay(permit).await;
        let cmd = Finish {
            lease,
            proof: outcome.proof,
            cause: outcome.cause,
        };
        if retry(outcome.proof, outcome.bound, lease.generation, candidates) {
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
        if let (Proof::Complete(_), Some(body)) = (outcome.proof, outcome.terminal) {
            runtime.after_commit(lease, Some(body)).await;
            return Ok(());
        }
        runtime.after_commit(lease, None).await;
        return Err(runtime.failed(outcome.proof));
    }
}
