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
