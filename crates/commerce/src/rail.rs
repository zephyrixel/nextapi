use crate::{Tender, VerifiedFact};
use core_types::{InstantUtc, OrderId, RefundId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailKind {
    Simulated,
    Easypay,
    Alipay,
    Wxpay,
    Stripe,
    Airwallex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceId(pub u64);
#[derive(Clone)]
pub struct Instance {
    pub id: InstanceId,
    pub kind: RailKind,
    pub merchant: String,
    pub revision: u64,
    pub accepts_new: bool,
    pub remaining: Option<Tender>,
}

pub struct ChargeRequest {
    pub order: OrderId,
    pub amount: Tender,
    pub expires_at: InstantUtc,
}

pub struct ChargeRef {
    pub remote: Option<String>,
    pub order: OrderId,
    pub instance: InstanceId,
    pub merchant: String,
}

pub struct Checkout {
    pub remote: Option<String>,
    pub action: CheckoutAction,
}

pub enum CheckoutAction {
    QrCode(String),
    Redirect(String),
    Component { reference: String },
    Pending,
}

pub enum NoticeMethod {
    Get,
    Post,
}

/// The ingress supplies bounded original bytes for verification only.
pub struct BoundedNotice {
    pub method: NoticeMethod,
    pub raw_query: Box<[u8]>,
    pub headers: Vec<(String, Box<[u8]>)>,
    pub body: Box<[u8]>,
}

pub enum NoticeEvidence {
    Verified(VerifiedFact),
    RequiresQuery(ChargeRef),
}

pub enum NoticeOutcome {
    Persisted,
    Rejected,
    Retry,
}

pub struct RailReply {
    pub status: u16,
    pub content_type: String,
    pub body: Box<[u8]>,
}

pub struct RefundRef {
    pub original: crate::Receipt,
    pub id: RefundId,
}

pub struct RefundRequest {
    pub action: RefundRef,
    pub amount: Tender,
}

pub enum RefundFact {
    Completed(RefundRef, Tender),
    Failed(RefundRef),
    Pending(RefundRef),
    Unknown(RefundRef),
}

#[derive(Debug)]
pub enum VerifyError {
    Malformed,
    Invalid,
    WrongMerchant,
    Unsupported,
    Unavailable,
}

#[derive(Debug)]
pub enum RailError {
    Rejected,
    Unavailable,
    Unsupported,
    UnknownOutcome,
}

pub trait PaymentRail: Send + Sync {
    fn create(
        &self,
        instance: &Instance,
        order: ChargeRequest,
    ) -> impl Future<Output = Result<Checkout, RailError>> + Send;
    fn verify(
        &self,
        instance: &Instance,
        notice: BoundedNotice,
    ) -> impl Future<Output = Result<NoticeEvidence, VerifyError>> + Send;
    fn query(
        &self,
        instance: &Instance,
        reference: ChargeRef,
    ) -> impl Future<Output = Result<VerifiedFact, RailError>> + Send;
    fn refund(
        &self,
        instance: &Instance,
        request: RefundRequest,
    ) -> impl Future<Output = Result<RefundFact, RailError>> + Send;
    fn query_refund(
        &self,
        instance: &Instance,
        action: RefundRef,
    ) -> impl Future<Output = Result<RefundFact, RailError>> + Send;
    fn acknowledge(&self, outcome: NoticeOutcome) -> RailReply;
}
