//! One cent is exactly 10^6 ledger atoms. Reversing a partial payment at
//! its original rate is additive, even at the minimum positive rate.
use core_types::{Amount, Currency};

pub fn rebate(minor_units: i64, basis_points: i32) -> Option<Amount> {
    if minor_units == 0 || !(1..=10_000).contains(&basis_points) {
        return None;
    }
    let atoms = i128::from(minor_units) * i128::from(basis_points) * 100;
    Amount::from_atoms(Currency::parse("USD").ok()?, atoms).ok()
}

/// Reverse only the outstanding portion of the original reward.
pub fn refund(
    minor: i64,
    remaining: i64,
    rate: i32,
) -> Result<Option<Amount>, crate::PaymentIssue> {
    if remaining <= 0 {
        return Ok(None);
    }
    rebate(-minor.min(remaining), rate)
        .map(Some)
        .ok_or(crate::PaymentIssue::Invalid)
}

#[derive(Clone, Copy)]
pub enum Withdrawal {
    Wallet,
    Offline,
}

pub enum WithdrawalError {
    InvalidAmount,
    Insufficient,
}

impl Withdrawal {
    pub fn valid_amount(amount: &Amount) -> bool {
        amount.atoms() > 0
    }

    pub fn wallet_credit(
        self,
        amount: &Amount,
        has_balance: bool,
    ) -> Result<Option<&Amount>, WithdrawalError> {
        if !Self::valid_amount(amount) {
            return Err(WithdrawalError::InvalidAmount);
        }
        if !has_balance {
            return Err(WithdrawalError::Insufficient);
        }
        Ok(match self {
            Self::Wallet => Some(amount),
            Self::Offline => None,
        })
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Wallet => "wallet",
            Self::Offline => "offline",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_refunds_exactly_reverse_the_award() {
        let earned = rebate(101, 333).expect("valid").atoms();
        assert_eq!(earned, 3_363_300);
        assert_eq!(
            earned
                + rebate(-1, 333).expect("cent").atoms()
                + rebate(-100, 333).expect("dollar").atoms(),
            0
        );
        assert!(rebate(1, 10_001).is_none());
    }
}
