//! Charge a collection of disjoint dimensions as one exact fraction.
//! Prices are expressed in currency units. Only the final sum is quantized.
use crate::{Completeness, Meter, PricingError as Error, Ratio, UnitPrice};
use core_types::{Amount, Currency};
use num_rational::BigRational;
use num_traits::ToPrimitive;

fn fraction(ratio: &Ratio) -> BigRational {
    BigRational::new(ratio.numerator.into(), ratio.denominator.get().into())
}

pub(crate) fn rate(
    currency: &Currency,
    rates: &[UnitPrice],
    meter: &Meter,
    multipliers: &[Ratio],
) -> Result<Amount, Error> {
    if !matches!(meter.completeness, Completeness::Complete) || meter.quantities.is_empty() {
        return Err(Error::MissingBound);
    }
    let mut total = BigRational::default();
    for (index, q) in meter.quantities.iter().enumerate() {
        if meter.quantities[..index].iter().any(|item| {
            use crate::Dimension::{ImageCount, TotalTokens};
            item.dimension == q.dimension
                || (item.unit == q.unit
                    && (matches!(item.dimension, TotalTokens | ImageCount)
                        || matches!(q.dimension, TotalTokens | ImageCount)))
        }) {
            return Err(Error::InvalidRule);
        }
        let mut applicable = rates.iter().filter(|r| {
            r.dimension == q.dimension
                && q.value >= r.range.from
                && r.range.to_exclusive.is_none_or(|end| q.value < end)
        });
        let rate = applicable.next().ok_or(Error::MissingPrice)?;
        if applicable.next().is_some() || rate.price.numerator < 0 {
            return Err(Error::InvalidRule);
        }
        if rate.unit != q.unit || !q.dimension.supports(&q.unit) {
            return Err(Error::UnsupportedUnit);
        }
        total += fraction(&rate.price) * BigRational::new(q.value.into(), rate.per.get().into());
    }
    for ratio in multipliers {
        if ratio.numerator < 0 {
            return Err(Error::InvalidRule);
        }
        total *= fraction(ratio)
    }
    let atoms = total * BigRational::from_integer(10_i128.pow(Amount::SCALE as u32).into());
    let n = atoms
        .round()
        .to_integer()
        .to_i128()
        .ok_or(Error::Overflow)?;
    Amount::from_atoms(currency.clone(), n).map_err(|_| Error::Overflow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Dimension, Quantity, Unit, UnitRange};

    #[test]
    fn prices_disjoint_dimensions_and_rejects_shared_unit_errors() {
        use Dimension::*;
        use Unit::*;
        let mut meter = Meter {
            quantities: vec![],
            completeness: Completeness::Complete,
            response_model: None,
            confirmed_tier: None,
        };
        let mut rates = vec![];
        // Each component contributes one cent before the multiplier.
        for (dimension, unit, per) in [
            (Input, Tokens, 1000_u64),
            (Output, Tokens, 1000),
            (Reasoning, Tokens, 1000),
            (CacheRead, Tokens, 1000),
            (CacheWrite, Tokens, 1000),
            (CacheStorage, ByteSeconds, 3600),
            (
                Image {
                    size: "small".into(),
                },
                Images,
                1,
            ),
            (
                Image {
                    size: "large".into(),
                },
                Images,
                1,
            ),
            (Video { height: 720 }, Seconds, 60),
            (SearchSuccess, Requests, 1),
            (Speech, Characters, 100),
            (Audio, Milliseconds, 1000),
            (Request, Requests, 1),
        ] {
            meter.quantities.push(Quantity {
                dimension: dimension.clone(),
                unit: unit.clone(),
                value: per,
            });
            rates.push(UnitPrice {
                dimension,
                unit,
                range: UnitRange {
                    from: 0,
                    to_exclusive: None,
                },
                price: Ratio {
                    numerator: 1,
                    denominator: 100.try_into().unwrap(),
                },
                per: per.try_into().unwrap(),
            });
        }
        let currency = Currency::parse("USD").unwrap();
        let multiplier = Ratio {
            numerator: 3,
            denominator: 2.try_into().unwrap(),
        };
        assert_eq!(
            rate(&currency, &rates, &meter, &[multiplier])
                .unwrap()
                .atoms(),
            19_500_000
        );
        // The meter and price can agree on the same nonsensical unit.
        rates[0].unit = Seconds;
        meter.quantities[0].unit = Seconds;
        assert!(matches!(
            rate(&currency, &rates, &meter, &[]),
            Err(Error::UnsupportedUnit)
        ));
    }

    #[test]
    fn aggregates_subatom_components_before_rounding() {
        let dimensions = [Dimension::Input, Dimension::Output];
        let rates = dimensions.clone().map(|dimension| UnitPrice {
            dimension,
            unit: Unit::Tokens,
            range: UnitRange {
                from: 0,
                to_exclusive: None,
            },
            price: Ratio {
                numerator: 4,
                denominator: 1_000_000_000.try_into().unwrap(),
            },
            per: 1.try_into().unwrap(),
        });
        let mut meter = Meter {
            quantities: dimensions
                .map(|dimension| Quantity {
                    dimension,
                    unit: Unit::Tokens,
                    value: 1,
                })
                .into(),
            completeness: Completeness::Complete,
            response_model: None,
            confirmed_tier: None,
        };
        let currency = Currency::parse("USD").unwrap();
        assert_eq!(rate(&currency, &rates, &meter, &[]).unwrap().atoms(), 1);
        meter.quantities[1].dimension = Dimension::Input;
        assert!(matches!(
            rate(&currency, &rates, &meter, &[]),
            Err(Error::InvalidRule)
        ));
    }
}
