use crate::write::{AuthenticatedWrite, Failure};
use access::Actor;
use chrono::{DateTime, Utc};
use core_types::{AccountId, Amount};
use ledger::reconciliation::{BalanceCheck, LimitScope, WindowCheck};
use std::future::Future;

pub trait Reconciliation: Clone + Send + Sync + 'static {
    fn reconcile(
        &self,
        actor: &Actor,
    ) -> impl Future<Output = Result<Vec<BalanceCheck>, Failure>> + Send;
    fn window_checks(
        &self,
        actor: &Actor,
    ) -> impl Future<Output = Result<Vec<WindowCheck>, Failure>> + Send;
}

pub trait Repair: Clone + Send + Sync + 'static {
    fn rebuild(
        &self,
        write: AuthenticatedWrite,
        owner: i64,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
    fn rebuild_window(
        &self,
        write: AuthenticatedWrite,
        window: i64,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait Archive: Clone + Send + Sync + 'static {
    fn archive(
        &self,
        write: AuthenticatedWrite,
        until: DateTime<Utc>,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait Limits: Clone + Send + Sync + 'static {
    fn reset_account_limit(
        &self,
        write: AuthenticatedWrite,
        account: AccountId,
        previous: i64,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
    fn add_limit(
        &self,
        write: AuthenticatedWrite,
        scope: LimitScope,
        period: &str,
        ceiling: &Amount,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait AccountLimits: Clone + Send + Sync + 'static {
    fn account_limits(
        &self,
        account: AccountId,
    ) -> impl Future<Output = Result<Vec<AccountLimit>, Failure>> + Send;
}

pub struct AccountLimit {
    pub id: i64,
    pub period: String,
    pub ceiling: String,
}

pub trait Wallets: Clone + Send + Sync + 'static {
    fn wallet(
        &self,
        user: core_types::UserId,
    ) -> impl Future<Output = Result<ledger::reconciliation::Wallet, Failure>> + Send;
}
