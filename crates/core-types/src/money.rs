pub enum UnitError {
    InvalidCode,
    Unsupported,
}

pub enum RangeError {
    OutOfRange,
}

pub enum AmountError {
    InvalidDecimal,
    PrecisionLoss,
    CurrencyMismatch,
    Range(RangeError),
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Currency(String);

impl Currency {
    pub fn parse(_code: &str) -> Result<Self, UnitError> {
        todo!()
    }

    pub fn code(&self) -> &str {
        todo!()
    }
}

/// Signed ledger value, scaled by 10^8 with at most 28 digits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Amount {
    currency: Currency,
    atoms: i128,
}

impl Amount {
    pub fn from_atoms(_currency: Currency, _atoms: i128) -> Result<Self, RangeError> {
        todo!()
    }

    pub fn parse_exact(_currency: Currency, _decimal: &str) -> Result<Self, AmountError> {
        todo!()
    }

    pub fn currency(&self) -> &Currency {
        todo!()
    }

    pub fn atoms(&self) -> i128 {
        todo!()
    }

    pub fn checked_add(&self, _rhs: &Self) -> Result<Self, AmountError> {
        todo!()
    }

    pub fn checked_sub(&self, _rhs: &Self) -> Result<Self, AmountError> {
        todo!()
    }
}
