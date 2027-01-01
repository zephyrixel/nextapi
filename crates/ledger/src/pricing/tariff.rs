use super::{PricingError, tariff_period_applies};
use crate::charge;
use bigdecimal::BigDecimal;
use core_types::Amount;

/// Historical schedules retain the persisted decimal text and period order.
pub struct Tariff {
    pub revision: Option<i64>,
    pub usage_only: bool,
    pub enforce_grant_window: bool,
    pub periods: Vec<Period>,
}

pub struct Period {
    pub layer: String,
    pub zone: String,
    pub weekdays: bool,
    pub start_minute: i32,
    pub end_minute: i32,
    pub factor: String,
}

/// A replacement whose structure is valid. Decimal validation remains per
/// period, after revision comparison and only when applying a fresh write.
pub struct Replacement {
    usage_only: bool,
    enforce_grant_window: bool,
    periods: Vec<Period>,
}

impl Replacement {
    pub fn checked(
        usage_only: bool,
        enforce_grant_window: bool,
        periods: Vec<Period>,
    ) -> Result<Self, PricingError> {
        use PricingError::InvalidRule;
        if periods.len() > 48 || (!usage_only && !enforce_grant_window) {
            return Err(InvalidRule);
        }
        let mut occupied = [[false; 1440]; 2];
        let mut zones = [None, None];
        for period in &periods {
            let layer = layer(&period.layer)?;
            let start = period.start_minute;
            let end = period.end_minute;
            if !(0..1440).contains(&start)
                || !(0..=1440).contains(&end)
                || start == end
                || period.zone.is_empty()
                || period.zone == "Local"
                || zones[layer]
                    .replace(period.zone.as_str())
                    .is_some_and(|zone| zone != period.zone)
            {
                return Err(InvalidRule);
            }
            let end = if end < start { end + 1440 } else { end };
            for minute in start..end {
                if std::mem::replace(&mut occupied[layer][(minute % 1440) as usize], true) {
                    return Err(InvalidRule);
                }
            }
        }
        Ok(Self {
            usage_only,
            enforce_grant_window,
            periods,
        })
    }

    pub fn into_parts(self) -> (bool, bool, Vec<Period>) {
        (self.usage_only, self.enforce_grant_window, self.periods)
    }
}

impl Period {
    pub fn publication_factor(&self) -> Result<Amount, PricingError> {
        let factor = charge::usd(&self.factor).map_err(|_| PricingError::InvalidRule)?;
        let scale = 10_i128.pow(Amount::SCALE as u32);
        if !(scale / 100..=100 * scale).contains(&factor.atoms()) {
            return Err(PricingError::InvalidRule);
        }
        Ok(factor)
    }
}

fn layer(value: &str) -> Result<usize, PricingError> {
    match value {
        "group" => Ok(0),
        "channel" => Ok(1),
        _ => Err(PricingError::InvalidRule),
    }
}

pub struct LocalPeriod {
    pub period: Period,
    pub minute: i32,
    pub day: i32,
}

pub struct Factors([Option<Amount>; 2]);

impl Factors {
    pub fn at(periods: impl IntoIterator<Item = LocalPeriod>) -> Result<Self, PricingError> {
        let mut layers = [None, None];
        for row in periods {
            let p = row.period;
            if tariff_period_applies(
                p.start_minute,
                p.end_minute,
                p.weekdays,
                row.minute,
                row.day,
            ) && layers[layer(&p.layer)?]
                .replace(charge::usd(&p.factor).map_err(|_| PricingError::InvalidRule)?)
                .is_some()
            {
                return Err(PricingError::InvalidRule);
            }
        }
        Ok(Self(layers))
    }

    /// Retain the scale of each applied layer and of the membership input.
    pub fn exact(&self, membership: &str) -> Result<String, PricingError> {
        let membership: BigDecimal = membership.parse().map_err(|_| PricingError::InvalidRule)?;
        let (mut coefficient, mut scale) = membership.into_bigint_and_scale();
        for factor in self.0.iter().flatten() {
            coefficient *= factor.atoms();
            scale += Amount::SCALE;
        }
        Ok(BigDecimal::new(coefficient, scale).to_plain_string())
    }

    pub fn discovery(&self, membership: &str) -> Result<Option<Amount>, PricingError> {
        // Model visibility uses the exact product with the existing strict
        // amount parser, which accepts trailing zeros but rejects precision loss.
        Ok(charge::usd(&self.exact(membership)?).ok())
    }

    pub fn rounded(&self, membership: &str) -> Result<Amount, PricingError> {
        let membership = charge::usd(membership).map_err(|_| PricingError::InvalidRule)?;
        let factors = self.0.iter().flatten().cloned().collect::<Vec<_>>();
        charge::scaled(&membership, 1, 1, &factors).map_err(|_| PricingError::Overflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn period(layer: &str, start_minute: i32, end_minute: i32) -> Period {
        Period {
            layer: layer.into(),
            zone: "Asia/Shanghai".into(),
            weekdays: true,
            start_minute,
            end_minute,
            factor: "1.00000001".into(),
        }
    }

    #[test]
    fn midnight_overlap_is_per_layer() {
        let periods = || {
            vec![
                period("channel", 1300, 50),
                period("channel", 50, 65),
                period("group", 0, 60),
            ]
        };
        assert!(Replacement::checked(false, true, periods()).is_ok());
        let mut overlap = periods();
        overlap.push(period("channel", 49, 50));
        assert!(Replacement::checked(false, true, overlap).is_err());
    }

    #[test]
    fn exact_product_is_distinct_from_the_frozen_factor() {
        let factors = Factors::at(["group", "channel"].map(|layer| LocalPeriod {
            period: period(layer, 1300, 60),
            minute: 30,
            day: 6,
        }))
        .unwrap();
        assert_eq!(factors.exact("1").unwrap(), "1.0000000200000001");
        assert!(factors.discovery("1").unwrap().is_none());
        assert_eq!(factors.rounded("1").unwrap().to_string(), "1.00000002");

        let factors = Factors::at([LocalPeriod {
            period: Period {
                factor: "1.00000000".into(),
                ..period("group", 0, 60)
            },
            minute: 30,
            day: 1,
        }])
        .unwrap();
        assert_eq!(factors.exact("1.00000000").unwrap(), "1.0000000000000000");
        assert_eq!(
            factors.discovery("1.00000000").unwrap(),
            Some(charge::usd("1").unwrap())
        );
    }
}
