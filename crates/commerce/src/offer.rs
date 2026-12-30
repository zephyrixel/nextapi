use crate::Instance;
use core_types::{Currency, InstantUtc, Period, UserId};
use ledger::{Benefit, Ratio};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tender {
    pub currency: Currency,
    pub minor_units: i128,
    pub scale: u8,
}

pub enum ProductKind {
    TopUp,
    Plan,
}

#[derive(Clone, Copy)]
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
    product: Product,
    buyer: UserId,
    limits: &SaleLimits,
    instances: &[Instance],
    at: InstantUtc,
) -> Result<OrderPlan, SaleError> {
    if !product.validity.contains(at) || product.benefits.is_empty() {
        return Err(SaleError::Unavailable);
    }
    let price = &product.price;
    let compatible =
        |other: &Tender| other.currency == price.currency && other.scale == price.scale;
    if ![
        &product.fee,
        &limits.minimum,
        &limits.maximum,
        &limits.daily_remaining,
    ]
    .into_iter()
    .all(compatible)
    {
        return Err(SaleError::InvalidCurrency);
    }
    let total = price
        .minor_units
        .checked_add(product.fee.minor_units)
        .ok_or(SaleError::OutsideLimits)?;
    if price.minor_units <= 0
        || product.fee.minor_units < 0
        || total < limits.minimum.minor_units
        || total > limits.maximum.minor_units
        || total > limits.daily_remaining.minor_units
    {
        return Err(SaleError::OutsideLimits);
    }
    if limits.pending >= limits.max_pending {
        return Err(SaleError::TooManyPending);
    }
    if limits.cancellations >= limits.max_cancellations {
        return Err(SaleError::CancellationLimit);
    }
    let instance = instances
        .iter()
        .find(|i| {
            i.accepts_new
                && i.remaining
                    .as_ref()
                    .is_none_or(|r| compatible(r) && r.minor_units >= total)
        })
        .ok_or(SaleError::NoInstance)?
        .clone();
    Ok(OrderPlan {
        buyer,
        expires_at: product.validity.end(),
        product,
        instance,
    })
}
