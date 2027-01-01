use crate::write::{AuthenticatedWrite, Failure};
use std::future::Future;

pub struct CreditOffer {
    pub remaining: u32,
    pub ticket: Option<String>,
}

pub trait Credits: Clone + Send + Sync + 'static {
    fn credit(&self, account: i64) -> impl Future<Output = Result<CreditOffer, Failure>> + Send;
    fn redeem(
        &self,
        write: AuthenticatedWrite,
        account: i64,
        ticket: String,
    ) -> impl Future<Output = Result<String, Failure>> + Send;
}
