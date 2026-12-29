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

pub fn decide(_order: &Order, _fact: VerifiedFact) -> Result<Effect, Conflict> {
    todo!()
}
