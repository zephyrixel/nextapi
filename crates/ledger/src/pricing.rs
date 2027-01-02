pub mod publication;
pub mod tariff;

use core_types::Amount;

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
    pub fn requires_input(&self) -> bool {
        self.output_unit.is_some()
    }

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
        if self.requires_input() {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PricingError {
    InvalidRule,
    Overflow,
}

pub fn tariff_period_applies(start: i32, end: i32, weekdays: bool, minute: i32, day: i32) -> bool {
    let overnight = start > end;
    let continuation = overnight && minute < end;
    let day = if continuation { (day + 5) % 7 + 1 } else { day };
    (!weekdays || day < 6) && (continuation || (minute >= start && (overnight || minute < end)))
}

/// Compute a preview at the same rounding boundary as the frozen rate.
pub fn preview(
    rate: &Rate,
    usage: Option<Usage>,
    factor: &str,
    cost_factor: Option<&str>,
    usage_only: bool,
) -> Result<(Option<Amount>, Option<Amount>), PricingError> {
    let quote = |factor: &str| match &usage {
        Some(usage) => rate.charge_with(usage, Some(factor)),
        None => rate.clone().with_factor(factor).maximum(1),
    };
    let price = if usage_only {
        Some(crate::charge::usd("0").map_err(|_| PricingError::InvalidRule)?)
    } else if usage.is_some() || rate.output_unit.is_none() {
        Some(quote(factor)?)
    } else {
        None
    };
    let profit = match (&price, cost_factor) {
        (Some(price), Some(cost)) => Some(
            Amount::from_atoms(
                price.currency().clone(),
                price.atoms() - quote(cost)?.atoms(),
            )
            .map_err(|_| PricingError::Overflow)?,
        ),
        _ => None,
    };
    Ok((price, profit))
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
