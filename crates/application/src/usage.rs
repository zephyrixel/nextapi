use crate::write::{AuthenticatedWrite, Failure};
use access::Actor;
use gateway::{
    chat::Proof,
    usage::{Call, Diagnostic, Filter, Review},
};
use std::future::Future;

pub trait Read: Clone + Send + Sync + 'static {
    fn usage(
        &self,
        user: i64,
        id: Option<i64>,
        filter: Filter,
    ) -> impl Future<Output = Result<Vec<Call>, Failure>> + Send;
    fn reviews(
        &self,
        actor: &Actor,
        filter: Filter,
    ) -> impl Future<Output = Result<Vec<Review>, Failure>> + Send;
    fn diagnostic(
        &self,
        actor: &Actor,
        id: i64,
    ) -> impl Future<Output = Result<Diagnostic, Failure>> + Send;
}

pub type Resolve = (AuthenticatedWrite, i64, Resolution);

pub struct Resolution {
    proof: Proof,
    evidence: String,
}

impl Resolution {
    pub fn checked(
        decision: &str,
        units: Option<u32>,
        input_units: Option<u32>,
        evidence_ids: Vec<String>,
        reason: String,
    ) -> Result<Self, Failure> {
        if !gateway::usage::review_evidence(&evidence_ids, &reason) {
            return Err(Failure::Invalid);
        }
        let proof =
            gateway::usage::review_proof(decision, units, input_units).ok_or(Failure::Invalid)?;
        let evidence =
            serde_json::to_string(&(evidence_ids, reason)).map_err(|_| Failure::Invalid)?;
        Ok(Self { proof, evidence })
    }

    pub fn into_parts(self) -> (Proof, String) {
        (self.proof, self.evidence)
    }

    pub async fn apply<F: Future<Output = Result<Option<i64>, Failure>>>(
        self,
        resolve: impl FnOnce(Resolve) -> F,
        wake: &crate::catalog::WakeAccount,
        write: AuthenticatedWrite,
        call: i64,
    ) -> Result<(), Failure> {
        if let Some(account) = resolve((write, call, self)).await? {
            wake(account).await;
        }
        Ok(())
    }
}
