use super::{PricingError, Rate};
use crate::{MeterSpec, charge::usd};

/// Publication checks only apply to new rates. Frozen rates retain their
/// historical decoding and use the ordinary calculation methods.
pub fn validate(rate: &Rate, meter: MeterSpec) -> Result<(), PricingError> {
    use PricingError::InvalidRule;
    let read = |value: &str| usd(value).map_err(|_| InvalidRule);
    let ordinary = read(&rate.unit)?;
    if ordinary.atoms() <= 0 || rate.denominator <= 0 {
        return Err(InvalidRule);
    }
    if let Some(output) = &rate.output_unit
        && read(output)?.atoms() <= 0
    {
        return Err(InvalidRule);
    }
    if let Some(cached) = &rate.cached_unit
        && !(1..=ordinary.atoms()).contains(&read(cached)?.atoms())
    {
        return Err(InvalidRule);
    }
    if let Some(flex) = &rate.flex_multiplier
        && !(1..=10_i128.pow(core_types::Amount::SCALE as u32)).contains(&read(flex)?.atoms())
    {
        return Err(InvalidRule);
    }
    let mut previous = 0;
    for step in &rate.steps {
        if step.units_from <= previous
            || step.units_from > i64::from(u32::MAX)
            || read(&step.unit_price)?.atoms() <= 0
        {
            return Err(InvalidRule);
        }
        previous = step.units_from;
    }
    let sample = match meter {
        MeterSpec::IMAGES | MeterSpec::SEARCH => 1,
        MeterSpec::CACHE => 3600,
        _ => 30,
    };
    if rate.maximum(sample)?.atoms() <= 0 {
        return Err(InvalidRule);
    }
    Ok(())
}

/// A published rate covers the entire base range. Volume breaks belong to its steps.
pub fn supports_terms(
    source: &str,
    currency: &str,
    timezone: &str,
    tier: Option<&str>,
    from: &str,
    to: Option<&str>,
) -> bool {
    matches!(source, "explicit" | "channel" | "catalog" | "approved")
        && currency == "USD"
        && timezone == "UTC"
        && tier.is_none()
        && from == "0"
        && to.is_none()
}

pub fn supports_rate(
    meter: MeterSpec,
    split: bool,
    cached: bool,
    flex: bool,
    steps: usize,
    factors: usize,
) -> bool {
    (!split || (meter == MeterSpec::TOKENS && steps == 0))
        && (!cached || split)
        && (!flex || meter == MeterSpec::TOKENS)
        && steps <= 32
        && factors <= 8
}
