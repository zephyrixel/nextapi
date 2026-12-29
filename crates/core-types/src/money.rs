use bigdecimal::{BigDecimal, ToPrimitive};
use thiserror::Error;

#[derive(Debug, Eq, PartialEq, Error)]
pub enum UnitError {
    #[error("expected a three-letter uppercase currency code")]
    InvalidCode,
    #[error("unsupported currency")]
    Unsupported,
}

#[derive(Debug, Eq, PartialEq, Error)]
pub enum RangeError {
    #[error("amount exceeds numeric(28,8)")]
    OutOfRange,
}

#[derive(Debug, Eq, PartialEq, Error)]
pub enum AmountError {
    #[error("invalid decimal amount")]
    InvalidDecimal,
    #[error("amount requires more than eight fractional digits")]
    PrecisionLoss,
    #[error("amounts have different currencies")]
    CurrencyMismatch,
    #[error(transparent)]
    Range(#[from] RangeError),
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Currency(String);

impl Currency {
    /// Checks the code's shape. The site's enabled currencies are a separate policy.
    pub fn parse(code: &str) -> Result<Self, UnitError> {
        if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(UnitError::InvalidCode);
        }
        Ok(Self(code.to_owned()))
    }

    pub fn code(&self) -> &str {
        &self.0
    }
}

/// Signed ledger value, scaled by 10^8 with at most 28 digits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Amount {
    currency: Currency,
    atoms: i128,
}

impl Amount {
    pub const SCALE: i64 = 8;
    const LIMIT: u128 = 10_u128.pow(28);

    pub fn from_atoms(currency: Currency, atoms: i128) -> Result<Self, RangeError> {
        if atoms.unsigned_abs() >= Self::LIMIT {
            return Err(RangeError::OutOfRange);
        }
        Ok(Self { currency, atoms })
    }

    pub fn parse_exact(currency: Currency, decimal: &str) -> Result<Self, AmountError> {
        // The wire format is plain decimal. In particular, never expand an arbitrary exponent.
        let unsigned = decimal.strip_prefix(['-', '+']).unwrap_or(decimal);
        if !unsigned.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return Err(AmountError::InvalidDecimal);
        }
        let value = decimal
            .parse::<BigDecimal>()
            .map_err(|_| AmountError::InvalidDecimal)?
            .normalized();
        if value.fractional_digit_count() > Self::SCALE {
            return Err(AmountError::PrecisionLoss);
        }
        let (coefficient, _) = value.with_scale(Self::SCALE).into_bigint_and_scale();
        let atoms = coefficient.to_i128().ok_or(RangeError::OutOfRange)?;
        Ok(Self::from_atoms(currency, atoms)?)
    }

    pub fn currency(&self) -> &Currency {
        &self.currency
    }

    pub fn atoms(&self) -> i128 {
        self.atoms
    }

    pub fn checked_add(&self, rhs: &Self) -> Result<Self, AmountError> {
        self.combine(rhs, i128::checked_add)
    }

    pub fn checked_sub(&self, rhs: &Self) -> Result<Self, AmountError> {
        self.combine(rhs, i128::checked_sub)
    }

    fn combine(&self, rhs: &Self, op: fn(i128, i128) -> Option<i128>) -> Result<Self, AmountError> {
        if self.currency != rhs.currency {
            return Err(AmountError::CurrencyMismatch);
        }
        let atoms = op(self.atoms, rhs.atoms).ok_or(RangeError::OutOfRange)?;
        Ok(Self::from_atoms(self.currency.clone(), atoms)?)
    }
}

impl std::fmt::Display for Amount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = BigDecimal::new(self.atoms.into(), Self::SCALE);
        f.write_str(&value.to_plain_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amount(value: &str) -> Result<Amount, AmountError> {
        Amount::parse_exact(Currency::parse("USD").unwrap(), value)
    }

    #[test]
    fn decimal_input_never_rounds() {
        assert_eq!(amount("-0.000000000").unwrap().atoms(), 0);
        assert_eq!(amount("-1.0000000100").unwrap().atoms(), -100_000_001);
        assert_eq!(amount("0.000000001"), Err(AmountError::PrecisionLoss));
        for invalid in ["", ".", "1.2.3", "1e100", "1_000", "nan", " -1"] {
            assert_eq!(amount(invalid), Err(AmountError::InvalidDecimal));
        }
        assert_eq!(Currency::parse("usd"), Err(UnitError::InvalidCode));
    }

    #[test]
    fn arithmetic_enforces_currency_and_both_numeric_bounds() {
        let max = amount("99999999999999999999.99999999").unwrap();
        let min = amount("-99999999999999999999.99999999").unwrap();
        let atom = amount("0.00000001").unwrap();
        assert_eq!(max.checked_add(&min), amount("0"));
        assert_eq!(max.checked_add(&atom), Err(RangeError::OutOfRange.into()));
        assert_eq!(min.checked_sub(&atom), Err(RangeError::OutOfRange.into()));
        assert_eq!(
            amount("100000000000000000000"),
            Err(RangeError::OutOfRange.into())
        );
        let eur = Currency::parse("EUR").unwrap();
        assert_eq!(
            Amount::from_atoms(eur.clone(), i128::MIN),
            Err(RangeError::OutOfRange)
        );
        let other = Amount::from_atoms(eur, 0).unwrap();
        assert_eq!(atom.checked_sub(&other), Err(AmountError::CurrencyMismatch));
    }
}
