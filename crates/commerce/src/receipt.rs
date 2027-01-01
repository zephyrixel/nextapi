use crate::{ChargeRef, Tender};
use core_types::InstantUtc;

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
