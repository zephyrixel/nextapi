use crate::{Dimension, Funding, Meter, Unit, WindowRef};
use core_types::{Amount, Currency, GroupId, InstantUtc, Period};
use std::num::NonZeroU64;

/// Exact ratio before quantization to ledger units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ratio {
    pub numerator: i128,
    pub denominator: NonZeroU64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitRange {
    pub from: u64,
    pub to_exclusive: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitPrice {
    pub range: UnitRange,
    pub dimension: Dimension,
    pub unit: Unit,
    pub price: Ratio,
    pub per: NonZeroU64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PriceSource {
    Group(GroupId),
    Channel(u64),
    Catalog(u64),
    ApprovedDefault(u64),
    ExplicitFree(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelBasis {
    Requested,
    Display,
    Channel,
    Upstream,
    Response,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Models {
    pub requested: String,
    pub display: String,
    pub channel: String,
    pub upstream: String,
    pub response: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PricingError {
    MissingPrice,
    MissingBound,
    UnsupportedUnit,
    CurrencyMismatch,
    InvalidRule,
    Overflow,
}

impl PriceRule {
    fn priority(&self, terms: &Terms) -> Option<u8> {
        let model = match self.basis {
            ModelBasis::Requested => &terms.models.requested,
            ModelBasis::Display => &terms.models.display,
            ModelBasis::Channel => &terms.models.channel,
            ModelBasis::Upstream => &terms.models.upstream,
            ModelBasis::Response => terms.models.response.as_ref()?,
        };
        if model != &self.model || self.tier != terms.demand.confirmed_tier {
            return None;
        }
        Some(match self.source {
            PriceSource::Group(group) if group == terms.group => 0,
            PriceSource::Group(_) => return None,
            PriceSource::Channel(_) => 1,
            PriceSource::Catalog(_) => 2,
            PriceSource::ApprovedDefault(_) => 3,
            PriceSource::ExplicitFree(_) => 0,
        })
    }
    pub(crate) fn amount(&self, meter: &Meter) -> Result<Amount, PricingError> {
        if matches!(self.source, PriceSource::ExplicitFree(_)) {
            return Amount::from_atoms(self.ceiling.currency().clone(), 0)
                .map_err(|_| PricingError::Overflow);
        }
        crate::rating::rate(
            self.ceiling.currency(),
            &self.rates,
            meter,
            &self.multipliers,
        )
    }
}

pub fn quote(terms: &Terms, at: InstantUtc) -> Result<Quote, PricingError> {
    let mut eligible = terms
        .rules
        .iter()
        .filter(|r| r.valid.contains(at))
        .filter_map(|r| {
            r.priority(terms)
                .map(|p| (p, std::cmp::Reverse(r.version), r))
        })
        .collect::<Vec<_>>();
    eligible.sort_by_key(|(p, v, _)| (*p, *v));
    let &(priority, version, rule) = eligible.first().ok_or(PricingError::MissingPrice)?;
    if eligible
        .get(1)
        .is_some_and(|r| r.0 == priority && r.1 == version)
    {
        return Err(PricingError::InvalidRule);
    }
    if rule.ceiling.currency() != &terms.currency {
        return Err(PricingError::CurrencyMismatch);
    }
    let estimate = rule.amount(&terms.demand)?;
    if estimate.atoms() > rule.ceiling.atoms() {
        return Err(PricingError::MissingBound);
    }
    let allowed_responses = terms
        .rules
        .iter()
        .filter(|r| {
            matches!(r.basis, ModelBasis::Response)
                && r.valid.contains(at)
                && r.source == rule.source
                && r.tier == rule.tier
                && r.version == rule.version
                && r.ceiling.currency() == &terms.currency
                && r.ceiling.atoms() <= rule.ceiling.atoms()
        })
        .cloned()
        .collect();
    let terms_fingerprint = format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{}",
        rule, terms.models, terms.funding, terms.demand, terms.windows, terms.timezone
    )
    .into_bytes();
    Ok(Quote {
        at,
        timezone: terms.timezone.clone(),
        models: terms.models.clone(),
        rule: rule.clone(),
        allowed_responses,
        funding: terms.funding.clone(),
        windows: terms.windows.clone(),
        estimate,
        ceiling: rule.ceiling.clone(),
        terms_fingerprint,
    })
}
