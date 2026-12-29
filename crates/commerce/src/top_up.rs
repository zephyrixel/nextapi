use core_types::{Amount, OrderId};
use ledger::charge::usd;

pub const PRODUCT: &str = "balance";
pub const PRICE_MINOR: i64 = 10_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Payment {
    pub order: OrderId,
    pub transaction: i64,
    pub instance: i64,
    pub minor: i64,
}
pub enum Decision {
    Post(Amount),
    Duplicate,
    Mismatch,
}

pub fn confirm(expected: Payment, actual: Payment, paid: bool) -> Decision {
    if expected != actual
        || actual.minor != PRICE_MINOR
        || actual.instance <= 0
        || actual.transaction <= 0
    {
        return Decision::Mismatch;
    }
    if paid {
        return Decision::Duplicate;
    }
    Decision::Post(usd(&(PRICE_MINOR / 100).to_string()).expect("fixed USD product"))
}
