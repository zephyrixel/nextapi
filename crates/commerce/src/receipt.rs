use crate::{ChargeRef, LatePayment, Order, Tender};
use core_types::{InstantUtc, OrderId};

pub enum ConfirmationSource {
    Notification,
    Query,
}

pub struct Receipt {
    pub charge: ChargeRef,
    pub transaction: String,
    pub amount: Tender,
    pub source: ConfirmationSource,
    pub confirmed_at: InstantUtc,
}

pub enum VerifiedFact {
    Paid(Receipt),
    Pending(ChargeRef),
    Closed(ChargeRef),
    Unresolved(ChargeRef),
}

pub enum Effect {
    Duplicate,
    Confirm(Receipt),
    Late(Receipt, LatePayment),
    Review,
    Pending,
}

pub enum Conflict {
    WrongInstance,
    WrongMerchant,
    WrongOrder,
    AmountMismatch,
    CurrencyMismatch,
    ConflictingTransaction,
}

pub struct Confirm {
    pub order: OrderId,
    pub fact: VerifiedFact,
}

pub struct Confirmation {
    pub order: OrderId,
    pub effect: Effect,
}

pub fn decide(order: &Order, fact: VerifiedFact) -> Result<Effect, Conflict> {
    use crate::OrderState;
    let reference = match &fact {
        VerifiedFact::Paid(r) => &r.charge,
        VerifiedFact::Pending(r) | VerifiedFact::Closed(r) | VerifiedFact::Unresolved(r) => r,
    };
    if reference.order != order.id {
        return Err(Conflict::WrongOrder);
    }
    if reference.instance != order.terms.instance.id {
        return Err(Conflict::WrongInstance);
    }
    if reference.merchant != order.terms.instance.merchant {
        return Err(Conflict::WrongMerchant);
    }
    let receipt = match fact {
        VerifiedFact::Paid(r) => r,
        VerifiedFact::Unresolved(_) => return Ok(Effect::Review),
        _ => return Ok(Effect::Pending),
    };
    let product = &order.terms.product;
    if receipt.amount.currency != product.price.currency
        || receipt.amount.scale != product.price.scale
    {
        return Err(Conflict::CurrencyMismatch);
    }
    if receipt.amount.minor_units <= 0
        || product
            .price
            .minor_units
            .checked_add(product.fee.minor_units)
            != Some(receipt.amount.minor_units)
    {
        return Err(Conflict::AmountMismatch);
    }
    if receipt.transaction.trim().is_empty() {
        return Err(Conflict::ConflictingTransaction);
    }
    match &order.state {
        OrderState::Paid { receipt: old, .. } if old.transaction == receipt.transaction => {
            Ok(Effect::Duplicate)
        }
        OrderState::Paid { .. } => Err(Conflict::ConflictingTransaction),
        OrderState::UnderReview => Ok(Effect::Review),
        OrderState::Pending if receipt.confirmed_at < order.terms.expires_at => {
            Ok(Effect::Confirm(receipt))
        }
        _ => Ok(Effect::Late(receipt, product.late_payment)),
    }
}
