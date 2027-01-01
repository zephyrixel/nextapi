use crate::write::{AuthenticatedWrite, Failure};
use commerce::rebate::{Affiliate, Destination, Earning, Rule};
use core_types::{Amount, UserId};
use std::future::Future;

pub trait Read: Clone + Send + Sync + 'static {
    fn affiliates(
        &self,
        owner: Option<UserId>,
        after: Option<UserId>,
        search: &str,
    ) -> impl Future<Output = Result<Vec<Affiliate>, Failure>> + Send;
    fn earnings(
        &self,
        user: UserId,
        before: Option<i64>,
    ) -> impl Future<Output = Result<Vec<Earning>, Failure>> + Send;
}

pub trait Rules: Clone + Send + Sync + 'static {
    fn affiliate_rules(
        &self,
        write: AuthenticatedWrite,
        rules: Vec<Rule>,
        reason: String,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait Payouts: Clone + Send + Sync + 'static {
    fn cash_out(
        &self,
        write: AuthenticatedWrite,
        value: Amount,
        destination: Destination,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}
