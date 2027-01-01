use crate::write::{AuthenticatedWrite, Failure};
use commerce::subscription::{Detail, Grant, ListedWindow, Summary};
use core_types::{GroupId, SubscriptionId, UserId};
use std::future::Future;

pub trait Read: Clone + Send + Sync + 'static {
    fn subscriptions(
        &self,
        user: Option<UserId>,
        group: Option<GroupId>,
        before: Option<SubscriptionId>,
    ) -> impl Future<Output = Result<Vec<ListedWindow>, Failure>> + Send;
    fn subscription_summary(
        &self,
        user: UserId,
    ) -> impl Future<Output = Result<Vec<Summary>, Failure>> + Send;
    fn subscription_detail(
        &self,
        plan: SubscriptionId,
    ) -> impl Future<Output = Result<Detail, Failure>> + Send;
}

pub trait Write: Clone + Send + Sync + 'static {
    fn subscribe(
        &self,
        write: AuthenticatedWrite,
        grant: Grant,
    ) -> impl Future<Output = Result<(SubscriptionId, i64), Failure>> + Send;
    fn set_subscription(
        &self,
        write: AuthenticatedWrite,
        subscription: i64,
        expected: i64,
        revoked: bool,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    fn extend_subscription(
        &self,
        write: AuthenticatedWrite,
        subscription: i64,
        expected: i64,
        days: i32,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
