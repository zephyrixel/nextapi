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

pub fn estimate(quote: &Quote, basis: &CostBasis) -> Result<CostEstimate, CostError> {
    let Some(rates) = &basis.rates else {
        return Ok(CostEstimate::Unknown);
    };
    if basis.buffer.currency() != quote.ceiling.currency() || basis.buffer.atoms() < 0 {
        return Err(CostError::InvalidRate);
    }
    let expected = crate::rating::rate(
        quote.ceiling.currency(),
        rates,
        &basis.meter,
        std::slice::from_ref(&basis.multiplier),
    )
    .map_err(|err| match err {
        crate::PricingError::UnsupportedUnit => CostError::UnitMismatch,
        crate::PricingError::Overflow => CostError::Overflow,
        _ => CostError::InvalidRate,
    })?;
    Ok(CostEstimate::Known {
        expected,
        buffer: basis.buffer.clone(),
    })
}
