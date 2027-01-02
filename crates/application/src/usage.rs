use crate::write::{Failure, WriteMeta};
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
    fn reviews(&self, actor: &Actor) -> impl Future<Output = Result<Vec<Review>, Failure>> + Send;
    fn diagnostic(
        &self,
        actor: &Actor,
        id: i64,
    ) -> impl Future<Output = Result<Diagnostic, Failure>> + Send;
}

pub trait Resolve: Clone + Send + Sync + 'static {
    fn resolve(
        &self,
        actor: &Actor,
        write: WriteMeta,
        call: i64,
        proof: Proof,
        evidence: String,
    ) -> impl Future<Output = Result<Option<i64>, Failure>> + Send;
}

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

    pub async fn apply(
        self,
        store: &impl Resolve,
        wake: &crate::catalog::WakeAccount,
        actor: &Actor,
        write: WriteMeta,
        call: i64,
    ) -> Result<(), Failure> {
        if let Some(account) = store
            .resolve(actor, write, call, self.proof, self.evidence)
            .await?
        {
            wake(account).await;
        }
        Ok(())
    }
}
