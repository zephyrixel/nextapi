use crate::write::{AuthenticatedWrite, Failure};
use chrono::{DateTime, Utc};
use commerce::voucher::{VoucherCounts, VoucherOffer, VoucherRecord};
use std::future::Future;

pub trait Manage: Clone + Send + Sync + 'static {
    fn issue_voucher(
        &self,
        write: AuthenticatedWrite,
        offer: VoucherOffer<'_>,
    ) -> impl Future<Output = Result<(i64, bool), Failure>> + Send;
    fn revoke_voucher(
        &self,
        write: AuthenticatedWrite,
        voucher: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    fn edit_vouchers(
        &self,
        write: AuthenticatedWrite,
        keys: Vec<i64>,
        expires: Option<DateTime<Utc>>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub trait List: Clone + Send + Sync + 'static {
    fn vouchers(
        &self,
        owner: Option<i64>,
        before: Option<i64>,
    ) -> impl Future<Output = Result<Vec<VoucherRecord>, Failure>> + Send;
    fn voucher_counts(&self) -> impl Future<Output = Result<VoucherCounts, Failure>> + Send;
}

pub trait Redeem: Clone + Send + Sync + 'static {
    fn redeem(
        &self,
        write: AuthenticatedWrite,
        digest: &[u8],
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}
