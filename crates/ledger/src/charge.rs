//! Frozen Chat prices. The unit amount is in USD, ratios are dimensionless.
use core_types::{Amount, AmountError, Currency, RangeError};
use num_rational::BigRational;
use num_traits::ToPrimitive;

pub fn usd(decimal: &str) -> Result<Amount, AmountError> {
    Amount::parse_exact(Currency::parse("USD").expect("ISO code"), decimal)
}

pub fn usd_minor(minor: i64) -> Result<Amount, RangeError> {
    Amount::from_atoms(
        Currency::parse("USD").expect("ISO code"),
        i128::from(minor) * 1_000_000,
    )
}

pub fn charge(price: &Amount, units: u32) -> Result<Amount, RangeError> {
    let atoms = price
        .atoms()
        .checked_mul(units.into())
        .ok_or(RangeError::OutOfRange)?;
    Amount::from_atoms(price.currency().clone(), atoms)
}

pub fn scaled(
    price: &Amount,
    units: u32,
    per: i64,
    factors: &[Amount],
) -> Result<Amount, RangeError> {
    if per == 1 && factors.is_empty() {
        return charge(price, units);
    }
    weighted(&[(price, units)], per, factors)
}

/// Sum exact components before applying shared factors and rounding once.
pub fn weighted(
    components: &[(&Amount, u32)],
    per: i64,
    factors: &[Amount],
) -> Result<Amount, RangeError> {
    let &(price, _) = components.first().ok_or(RangeError::OutOfRange)?;
    if per <= 0
        || components
            .iter()
            .any(|(p, _)| p.currency() != price.currency())
    {
        return Err(RangeError::OutOfRange);
    }
    let mut value: BigRational = components
        .iter()
        .map(|&(p, units)| {
            BigRational::from_integer(p.atoms().into()) * BigRational::new(units.into(), per.into())
        })
        .sum();
    for factor in factors {
        if factor.atoms() < 0 {
            return Err(RangeError::OutOfRange);
        }
        value *= BigRational::new(
            factor.atoms().into(),
            10_i128.pow(Amount::SCALE as u32).into(),
        );
    }
    let atoms = value
        .round()
        .to_integer()
        .to_i128()
        .ok_or(RangeError::OutOfRange)?;
    Amount::from_atoms(price.currency().clone(), atoms)
}

pub fn cost(amount: &Amount, multiplier: &Amount) -> Result<Amount, RangeError> {
    scaled(amount, 1, 1, std::slice::from_ref(multiplier))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_after_all_factors() {
        for sign in [-1, 1] {
            let unit = Amount::from_atoms(Currency::parse("USD").unwrap(), sign * 78125).unwrap();
            assert_eq!(scaled(&unit, 1, 10, &[]).unwrap().atoms(), sign * 7813);
        }
        let atom = usd("0.00000001").unwrap();
        assert_eq!(weighted(&[(&atom, 1), (&atom, 1)], 2, &[]).unwrap(), atom);
        let factors = [usd("0.5").unwrap(), usd("2").unwrap()];
        assert_eq!(
            scaled(&usd("0.00000001").unwrap(), 1, 1, &factors)
                .unwrap()
                .atoms(),
            1
        );
        assert!(charge(&usd("99999999999999999999").unwrap(), 2).is_err());
    }
}
