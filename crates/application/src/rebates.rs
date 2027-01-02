use crate::write::Failure;
use commerce::rebate::{Affiliate, Earning};
use core_types::UserId;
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
