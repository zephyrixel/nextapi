use crate::{Dimension, Funding, Meter, Unit, WindowRef};
use core_types::{Amount, Currency, GroupId, InstantUtc, Period};
use std::num::NonZeroU64;

/// Exact ratio before quantization to ledger units.
pub struct Ratio {
    pub numerator: i128,
    pub denominator: NonZeroU64,
}

pub struct UnitRange {
    pub from: u64,
    pub to_exclusive: Option<u64>,
}

pub struct UnitPrice {
    pub range: UnitRange,
    pub dimension: Dimension,
    pub unit: Unit,
    pub price: Ratio,
    pub per: NonZeroU64,
}

pub enum PriceSource {
    Group(GroupId),
    Channel(u64),
    Catalog(u64),
    ApprovedDefault(u64),
    ExplicitFree(u64),
}

pub enum ModelBasis {
    Requested,
    Display,
    Channel,
    Upstream,
    Response,
}

pub struct Models {
    pub requested: String,
    pub display: String,
    pub channel: String,
    pub upstream: String,
    pub response: Option<String>,
}

pub struct PriceRule {
    pub version: u64,
    pub source: PriceSource,
    pub basis: ModelBasis,
    pub model: String,
    pub valid: Period,
    pub tier: Option<String>,
    pub rates: Vec<UnitPrice>,
    pub multipliers: Vec<Ratio>,
    pub ceiling: Amount,
}

pub struct Terms {
    pub group: GroupId,
    pub currency: Currency,
    pub models: Models,
    pub timezone: String,
    pub rules: Vec<PriceRule>,
    pub funding: Funding,
    pub demand: Meter,
    pub windows: Vec<WindowRef>,
}

#[non_exhaustive]
pub struct Quote {
    pub at: InstantUtc,
    pub timezone: String,
    pub models: Models,
    pub rule: PriceRule,
    pub allowed_responses: Vec<PriceRule>,
    pub funding: Funding,
    pub windows: Vec<WindowRef>,
    pub estimate: Amount,
    pub ceiling: Amount,
    pub terms_fingerprint: Vec<u8>,
}

pub enum PricingError {
    MissingPrice,
    MissingBound,
    UnsupportedUnit,
    CurrencyMismatch,
    InvalidRule,
    Overflow,
}

pub fn quote(_terms: &Terms, _at: InstantUtc) -> Result<Quote, PricingError> {
    todo!()
}
