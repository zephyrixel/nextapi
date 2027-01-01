use crate::{Dimension, Funding, Meter, Unit, WindowRef};
use core_types::{Amount, Currency, GroupId, InstantUtc, Period};
use std::num::NonZeroU64;

/// A provider-independent usage snapshot used by the frozen rate model.
/// Storage and transport crates convert their wire types at the boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Usage {
    pub tier: Option<String>,
    pub total: u32,
    pub input: Option<u32>,
    pub cached_input: Option<u32>,
    pub cache_written: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceStep {
    pub units_from: i64,
    pub unit_price: String,
}

/// The complete customer rate. It is pure domain data. SQL rows are decoded
/// by storage and converted to this type before any price decision is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rate {
    pub unit: String,
    pub output_unit: Option<String>,
    pub cached_unit: Option<String>,
    pub flex_multiplier: Option<String>,
    pub denominator: i64,
    pub factors: Vec<String>,
    pub steps: Vec<PriceStep>,
}

impl Rate {
    pub fn with_factor(mut self, factor: &str) -> Self {
        self.factors.push(factor.to_owned());
        self
    }

    pub fn charge(&self, usage: Usage) -> Result<Amount, PricingError> {
        self.charge_with(&usage, None)
    }

    pub(crate) fn charge_with(
        &self,
        usage: &Usage,
        factor: Option<&str>,
    ) -> Result<Amount, PricingError> {
        use crate::charge::{scaled, usd, weighted};

        let units = usage.total;
        if usage.input.is_some_and(|n| n > units)
            || usage.cache_written.is_some_and(|n| {
                usage
                    .input
                    .is_none_or(|input| n > input.saturating_sub(usage.cached_input.unwrap_or(0)))
            })
            || usage
                .cached_input
                .is_some_and(|n| usage.input.is_none_or(|input| n > input))
        {
            return Err(PricingError::InvalidRule);
        }
        let unit = self
            .steps
            .iter()
            .rev()
            .find(|s| s.units_from <= i64::from(units))
            .map_or(&self.unit, |step| &step.unit_price);
        let price = usd(unit).map_err(|_| PricingError::InvalidRule)?;
        let mut factors = self
            .factors
            .iter()
            .map(String::as_str)
            .chain(factor)
            .map(usd)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| PricingError::InvalidRule)?;
        if usage.tier.as_deref() == Some("flex")
            && let Some(discount) = &self.flex_multiplier
        {
            factors.push(usd(discount).map_err(|_| PricingError::InvalidRule)?);
        }
        match &self.output_unit {
            None => scaled(&price, units, self.denominator, &factors),
            Some(output) => {
                let input = usage.input.ok_or(PricingError::InvalidRule)?;
                let output = usd(output).map_err(|_| PricingError::InvalidRule)?;
                let cached = usage.cached_input.unwrap_or(0);
                let cache_price = self
                    .cached_unit
                    .as_deref()
                    .map(usd)
                    .transpose()
                    .map_err(|_| PricingError::InvalidRule)?;
                weighted(
                    &[
                        (&price, input - cached),
                        (cache_price.as_ref().unwrap_or(&price), cached),
                        (&output, units - input),
                    ],
                    self.denominator,
                    &factors,
                )
            }
        }
        .map_err(|_| PricingError::Overflow)
    }

    /// The largest frozen amount that can be incurred by the admission bound.
    /// Every tier boundary is checked because a discount can make the maximum
    /// occur immediately before a step.
    pub fn maximum(&self, bound: u32) -> Result<Amount, PricingError> {
        let mut highest = self.charge(Usage {
            tier: None,
            total: bound,
            input: Some(bound),
            cached_input: None,
            cache_written: None,
        })?;
        if self.output_unit.is_some() {
            let output = self.charge(Usage {
                tier: None,
                total: bound,
                input: Some(0),
                cached_input: None,
                cache_written: None,
            })?;
            if output.atoms() > highest.atoms() {
                highest = output;
            }
        }
        for step in &self.steps {
            if step.units_from > i64::from(bound) {
                break;
            }
            let end = u32::try_from(step.units_from)
                .map_err(|_| PricingError::InvalidRule)?
                .checked_sub(1)
                .ok_or(PricingError::InvalidRule)?;
            let charge = self.charge(Usage {
                tier: None,
                total: end,
                input: None,
                cached_input: None,
                cache_written: None,
            })?;
            if charge.atoms() > highest.atoms() {
                highest = charge;
            }
        }
        Ok(highest)
    }
}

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

/// For an overnight weekday period, the late segment belongs to its start day.
pub fn tariff_period_applies(start: i32, end: i32, weekdays: bool, minute: i32, day: i32) -> bool {
    let overnight = start > end;
    let continuation = overnight && minute < end;
    let day = if continuation { (day + 5) % 7 + 1 } else { day };
    (!weekdays || day < 6) && (continuation || (minute >= start && (overnight || minute < end)))
}

#[cfg(test)]
mod tariff_period_tests {
    use super::tariff_period_applies;

    #[test]
    fn overnight_weekdays_apply_through_saturday_morning() {
        assert!(tariff_period_applies(1380, 60, true, 59, 6));
        assert!(!tariff_period_applies(1380, 60, true, 60, 6));
        assert!(!tariff_period_applies(1380, 60, true, 0, 1));
        assert!(tariff_period_applies(1380, 60, true, 1380, 1));
    }
}
