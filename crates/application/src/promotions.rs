use crate::write::{AuthenticatedWrite, Failure};
use commerce::promotion::{Award, Campaign, Offer};
use std::future::Future;

pub trait Promotions: Clone + Send + Sync + 'static {
    fn save_promotion(
        &self,
        write: AuthenticatedWrite,
        offer: Offer,
        existing: Option<(i64, i64)>,
        digest: &[u8],
    ) -> impl Future<Output = Result<(i64, bool), Failure>> + Send;
    fn retire_promotion(
        &self,
        write: AuthenticatedWrite,
        promotion: i64,
        expected: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    fn promotions(
        &self,
        target: Option<i64>,
        before: Option<i64>,
    ) -> impl Future<Output = Result<Vec<Campaign>, Failure>> + Send;
    fn awards(
        &self,
        target: i64,
        before: Option<i64>,
    ) -> impl Future<Output = Result<Vec<Award>, Failure>> + Send;
}
