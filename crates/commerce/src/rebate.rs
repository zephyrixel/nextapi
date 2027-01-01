//! One cent is exactly 10^6 ledger atoms. Reversing a partial payment at
//! its original rate is additive, even at the minimum positive rate.
use core_types::{Amount, Currency, UserId};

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

pub struct Affiliate {
    pub user_id: i64,
    pub name: String,
    pub code: Option<String>,
    pub basis_points: i32,
    pub freeze_hours: i32,
    pub revision: i64,
    pub invited: i64,
    pub available: String,
    pub frozen: String,
    pub earnings: String,
}
pub struct Earning {
    pub id: i64,
    pub kind: String,
    pub amount: String,
    pub available_at: String,
    pub created_at: String,
}
pub struct Rule {
    pub user_id: String,
    pub revision: String,
    pub code: Option<String>,
    pub basis_points: i32,
    pub freeze_hours: i32,
}

pub enum Destination {
    Wallet,
    Offline { owner: UserId, receipt: Vec<u8> },
}

pub fn order_rules(mut rules: Vec<Rule>) -> Option<Vec<Rule>> {
    if !(1..=100).contains(&rules.len()) {
        return None;
    }
    rules.sort_by(|a, b| a.user_id.cmp(&b.user_id));
    Some(rules)
}

pub struct CheckedRule {
    pub user_id: i64,
    pub revision: i64,
    pub code: Option<String>,
    pub basis_points: i32,
    pub freeze_hours: i32,
}

pub fn checked_rules(rules: Vec<Rule>) -> Option<Vec<CheckedRule>> {
    let mut seen = std::collections::BTreeSet::new();
    rules
        .into_iter()
        .map(|rule| {
            let user_id = rule.user_id.parse().ok()?;
            let revision = rule.revision.parse().ok()?;
            if !seen.insert(user_id) || revision < 0 {
                return None;
            }
            Some(CheckedRule {
                user_id,
                revision,
                code: rule.code.map(|code| code.trim().to_ascii_uppercase()),
                basis_points: rule.basis_points,
                freeze_hours: rule.freeze_hours,
            })
        })
        .collect()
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
