pub struct Pending {
    pub id: i64,
    pub minor: i64,
    pub reason: String,
}

use crate::{
    Charge, PaidCharge, PaymentIssue, PaymentRail, RailError, RefundFact, RefundRef, RefundRequest,
    Tender, original, principal,
};
use core_types::{Amount, OrderId, RefundId};

pub struct RefundApplication {
    pub order: OrderId,
    pub minor: i64,
    pub reason: String,
}

impl RefundApplication {
    /// Refund requests are denominated in wallet cents, regardless of the original rail.
    pub const CURRENCY: &'static str = "USD";
    pub const SCALE: u8 = 2;

    pub fn accepts(currency: &str, scale: u8) -> bool {
        currency == Self::CURRENCY && scale == Self::SCALE
    }
}

pub struct Approval {
    pub order: OrderId,
    pub request: RefundId,
    pub reason: String,
}

pub struct RefundDispatch {
    pub charge: Charge,
    pub transaction: String,
    pub minor: i64,
    pub total: i64,
    pub dispatched: bool,
}

pub enum Resolution {
    Review,
    Release,
    Reverse(Amount),
}

pub trait RefundWriter: Sync {
    type Error;
    fn load(
        &self,
        action: RefundId,
    ) -> impl Future<Output = Result<Option<RefundDispatch>, Self::Error>> + Send;
    /// Only the worker which commits the first transition may send.
    fn mark_dispatched(
        &self,
        action: RefundId,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    fn record(
        &self,
        action: RefundId,
        returned: bool,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn recover(&self, action: RefundId) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

#[derive(Debug, thiserror::Error)]
pub enum RefundError<E> {
    #[error("refund storage failed: {0}")]
    Storage(#[from] E),
    #[error("invalid original charge: {0:?}")]
    Charge(PaymentIssue),
    #[error("refund not sent: {0:?}")]
    NotSent(RailError),
    #[error("unknown refund outcome: {0:?}")]
    Unconfirmed(RailError),
}

pub struct ProcessRefund;

impl ProcessRefund {
    pub fn hold(minor: i64) -> Result<Amount, PaymentIssue> {
        if minor <= 0 {
            return Err(PaymentIssue::Invalid);
        }
        principal(minor)
    }

    /// Requested credit includes the bonus. Only an exact conversion can be returned.
    pub fn amount(
        total: i64,
        claimed: i64,
        minor: i64,
        price: Option<i64>,
    ) -> Result<i64, PaymentIssue> {
        if minor <= 0 || claimed < 0 || total.checked_sub(claimed).is_none_or(|left| minor > left) {
            return Err(PaymentIssue::Conflict);
        }
        let scaled = i128::from(price.unwrap_or(total)) * i128::from(minor);
        if scaled % i128::from(total) != 0 {
            return Err(PaymentIssue::Invalid);
        }
        (scaled / i128::from(total))
            .try_into()
            .map_err(|_| PaymentIssue::Invalid)
    }

    pub async fn execute<S: RefundWriter, R: PaymentRail>(
        store: &S,
        rails: &[R],
        action: RefundId,
    ) -> Result<(), RefundError<S::Error>> {
        let Some(job) = store.load(action).await? else {
            return Ok(store.recover(action).await?);
        };
        let rail = original(rails, &job.charge.quote).map_err(RefundError::Charge)?;
        let minor = Self::amount(job.total, 0, job.minor, Some(job.charge.quote.minor))
            .map_err(RefundError::Charge)?;
        let reference = RefundRef {
            id: action,
            original: PaidCharge {
                charge: job.charge.reference(),
                transaction: job.transaction,
                amount: rail.price().clone(),
            },
        };
        let amount = Tender {
            minor_units: minor.into(),
            ..rail.price().clone()
        };
        let fact = if job.dispatched {
            rail.query_refund(reference.clone()).await
        } else {
            let send = rail
                .prepare_refund(RefundRequest {
                    action: reference.clone(),
                    amount: amount.clone(),
                })
                .await
                .map_err(RefundError::NotSent)?;
            if !store.mark_dispatched(action).await? {
                return Ok(());
            }
            send.await
        }
        .map_err(RefundError::Unconfirmed)?;
        // Neither a timeout nor unrelated evidence releases the hold.
        let returned = match fact {
            RefundFact::Completed(r, actual) if r == reference && actual == amount => true,
            RefundFact::Failed(r) if r == reference => false,
            RefundFact::Pending(r) if r == reference => return Ok(()),
            _ => return Err(RefundError::Unconfirmed(RailError::UnknownOutcome)),
        };
        store.record(action, returned).await?;
        Ok(store.recover(action).await?)
    }

    pub fn resolve(minor: i64, returned: Option<bool>) -> Result<Resolution, PaymentIssue> {
        match returned {
            Some(true) => principal(-minor).map(Resolution::Reverse),
            Some(false) => Ok(Resolution::Release),
            None => Ok(Resolution::Review),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_refund_requires_an_exact_conversion() {
        assert_eq!(ProcessRefund::amount(300, 100, 100, Some(240)).unwrap(), 80);
        assert!(matches!(
            ProcessRefund::amount(300, 250, 100, Some(240)),
            Err(PaymentIssue::Conflict)
        ));
        assert!(matches!(
            ProcessRefund::amount(300, 0, 101, Some(240)),
            Err(PaymentIssue::Invalid)
        ));
        assert!(matches!(
            ProcessRefund::resolve(100, None).unwrap(),
            Resolution::Review
        ));
        assert!(matches!(
            ProcessRefund::resolve(100, Some(false)).unwrap(),
            Resolution::Release
        ));
        let Resolution::Reverse(change) = ProcessRefund::resolve(100, Some(true)).unwrap() else {
            panic!("confirmed refund must reverse principal");
        };
        assert_eq!(change.atoms(), -100_000_000);
    }
}
