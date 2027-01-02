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

#[derive(Clone, PartialEq, Eq)]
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
    WechatBridge(Bridge),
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

#[derive(Clone, PartialEq, Eq)]
pub struct PaidCharge {
    pub charge: ChargeRef,
    pub transaction: String,
    pub amount: Tender,
}

#[derive(Clone, PartialEq, Eq)]
pub struct RefundRef {
    pub original: PaidCharge,
    pub id: RefundId,
}

pub struct RefundRequest {
    pub action: RefundRef,
    pub amount: Tender,
}

/// Prepared but not polled until the durable first-dispatch claim succeeds.
pub type PreparedRefund<'a> =
    std::pin::Pin<Box<dyn Future<Output = Result<RefundFact, RailError>> + Send + 'a>>;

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
    fn instance(&self) -> &Instance;
    fn method(&self) -> &str;
    fn quote(&self) -> crate::Quote;
    fn price(&self) -> &crate::Tender;
    fn daily_limit(&self) -> Option<i64>;
    fn create(
        &self,
        order: ChargeRequest,
    ) -> impl Future<Output = Result<Checkout, RailError>> + Send;
    fn verify(
        &self,
        notice: BoundedNotice,
    ) -> impl Future<Output = Result<NoticeEvidence, VerifyError>> + Send;
    fn query(
        &self,
        reference: ChargeRef,
    ) -> impl Future<Output = Result<VerifiedFact, RailError>> + Send;
    fn prepare_refund(
        &self,
        request: RefundRequest,
    ) -> impl Future<Output = Result<PreparedRefund<'_>, RailError>> + Send;
    fn query_refund(
        &self,
        action: RefundRef,
    ) -> impl Future<Output = Result<RefundFact, RailError>> + Send;
    fn acknowledge(&self, outcome: NoticeOutcome) -> RailReply;
}

pub struct Bridge {
    pub app_id: String,
    pub timestamp: String,
    pub nonce: String,
    pub package: String,
    pub signature: String,
}

pub trait PayerRail: PaymentRail {
    fn wechat_url(&self, state: &str) -> Result<String, RailError>;
    fn wechat_payer(&self, code: &str) -> impl Future<Output = Result<String, RailError>> + Send;
    fn wechat_prepay(
        &self,
        request: ChargeRequest,
        payer: String,
    ) -> impl Future<Output = Result<Bridge, RailError>> + Send;
}
