use crate::{Meter, Quote, Ratio, UnitPrice};
use core_types::{AccountId, Amount};
pub struct CostBasis {
    pub account: AccountId,
    pub revision: u64,
    pub rates: Option<Vec<UnitPrice>>,
    pub multiplier: Ratio,
    pub meter: Meter,
    pub buffer: Amount,
}

pub enum CostEstimate {
    Known { expected: Amount, buffer: Amount },
    Unknown,
}

pub enum CostError {
    UnitMismatch,
    InvalidRate,
    Overflow,
}

pub fn estimate(_quote: &Quote, _basis: &CostBasis) -> Result<CostEstimate, CostError> {
    todo!()
}
