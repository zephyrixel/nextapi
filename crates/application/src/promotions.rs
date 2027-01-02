use crate::write::{AuthenticatedWrite, Failure};
use commerce::promotion::{Award, Campaign, Offer};
use std::future::Future;

pub fn prepare(mut offer: Offer) -> Result<Offer, Failure> {
    if !offer.valid() {
        return Err(Failure::Invalid);
    }
    if let Some(domain) = offer.domain {
        offer.domain =
            Some(access::registration::normalize_domain(&domain).ok_or(Failure::Invalid)?);
    }
    offer.label = offer.label.trim().into();
    Ok(offer)
}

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
