use crate::write::Failure;
use access::{Actor, session::SessionRequest};
use std::future::Future;

pub struct Password {
    pub name: String,
    pub password: String,
    pub terms_revision: Option<String>,
}

pub enum Outcome {
    Factor { flow_id: String },
    ConfirmEmail { flow_id: String },
    Authenticated { actor: Box<Actor>, value: String },
}

pub trait Sessions: Clone + Send + Sync + 'static {
    fn password(
        &self,
        attempt: Password,
        locale: &'static str,
    ) -> impl Future<Output = Result<Outcome, Failure>> + Send;
    fn issue(
        &self,
        request: SessionRequest,
    ) -> impl Future<Output = Result<(Actor, String), Failure>> + Send;
    fn logout(&self, digest: Vec<u8>) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub trait Delegations: Clone + Send + Sync + 'static {
    fn delegate(
        &self,
        write: crate::write::AuthenticatedWrite,
        user: i64,
        expected: i64,
        permissions: access::policy::Permissions,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}
