use crate::Instance;
use core_types::{Currency, InstantUtc, Period, UserId};
use ledger::{Benefit, Ratio};

pub struct Tender {
    pub currency: Currency,
    pub minor_units: i128,
    pub scale: u8,
}

pub enum ProductKind {
    TopUp,
    Plan,
}

pub enum LatePayment {
    Fulfill,
    Refund,
    Review,
}

pub struct Product {
    pub id: u64,
    pub version: u64,
    pub kind: ProductKind,
    pub validity: Period,
    pub price: Tender,
    pub fee: Tender,
    pub exchange_rate: Ratio,
    pub benefits: Vec<Benefit>,
    pub late_payment: LatePayment,
}

pub struct SaleLimits {
    pub minimum: Tender,
    pub maximum: Tender,
    pub daily_remaining: Tender,
    pub pending: u32,
    pub max_pending: u32,
    pub cancellations: u32,
    pub max_cancellations: u32,
}

pub struct OrderPlan {
    pub buyer: UserId,
    pub product: Product,
    pub instance: Instance,
    pub expires_at: InstantUtc,
}

pub enum SaleError {
    Unavailable,
    OutsideLimits,
    TooManyPending,
    CancellationLimit,
    NoInstance,
    InvalidCurrency,
}

pub fn offer(
    _product: Product,
    _buyer: UserId,
    _limits: &SaleLimits,
    _instances: &[Instance],
    _at: InstantUtc,
) -> Result<OrderPlan, SaleError> {
    todo!()
}
