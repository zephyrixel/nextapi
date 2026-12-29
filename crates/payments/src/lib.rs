//! Channel-specific adapter contracts. Order state remains in commerce.
use commerce::{
    BoundedNotice, ChargeRef, ChargeRequest, CheckoutAction, Instance, NoticeEvidence,
    NoticeOutcome, PaymentRail, RailError, RailReply, RefundFact, RefundRef, RefundRequest,
    VerifiedFact, VerifyError,
};

#[allow(dead_code)]
pub struct Network {
    client: reqwest::Client,
    permitted_hosts: Vec<String>,
}

impl Network {
    pub fn new(
        _permitted_hosts: Vec<String>,
        _timeout: std::time::Duration,
    ) -> Result<Self, RailError> {
        todo!()
    }
}

macro_rules! rail_skeleton {
    ($adapter:ty) => {
        impl PaymentRail for $adapter {
            async fn create(
                &self,
                _instance: &Instance,
                _order: ChargeRequest,
            ) -> Result<CheckoutAction, RailError> {
                todo!()
            }
            async fn verify(
                &self,
                _instance: &Instance,
                _notice: BoundedNotice,
            ) -> Result<NoticeEvidence, VerifyError> {
                todo!()
            }
            async fn query(
                &self,
                _instance: &Instance,
                _reference: ChargeRef,
            ) -> Result<VerifiedFact, RailError> {
                todo!()
            }
            async fn refund(
                &self,
                _instance: &Instance,
                _request: RefundRequest,
            ) -> Result<RefundFact, RailError> {
                todo!()
            }
            async fn query_refund(
                &self,
                _instance: &Instance,
                _action: RefundRef,
            ) -> Result<RefundFact, RailError> {
                todo!()
            }
            fn acknowledge(&self, _outcome: NoticeOutcome) -> RailReply {
                todo!()
            }
        }
    };
}

pub mod airwallex;
pub mod alipay;
pub mod easypay;
pub mod simulated;
pub mod stripe;
pub mod wxpay;

pub enum Rail {
    Simulated(simulated::Simulated),
    Easypay(easypay::Easypay),
    Alipay(alipay::Alipay),
    Wxpay(wxpay::Wxpay),
    Stripe(stripe::Stripe),
    Airwallex(airwallex::Airwallex),
}

rail_skeleton!(Rail);
rail_skeleton!(simulated::Simulated);
rail_skeleton!(easypay::Easypay);
rail_skeleton!(alipay::Alipay);
rail_skeleton!(wxpay::Wxpay);
rail_skeleton!(stripe::Stripe);
rail_skeleton!(airwallex::Airwallex);
