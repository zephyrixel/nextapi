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

/// A bonus increases wallet credit but never earns a referral reward.
pub fn reward_base(credit: i64, principal: Option<i64>) -> i64 {
    principal.unwrap_or(credit)
}

/// Reverse only the outstanding portion of the original reward.
pub fn refund(
    minor: i64,
    base: i64,
    refunded: i64,
    rate: i32,
) -> Result<Option<Amount>, crate::PaymentIssue> {
    let remaining = base
        .checked_sub(refunded)
        .ok_or(crate::PaymentIssue::Invalid)?;
    if remaining <= 0 {
        return Ok(None);
    }
    rebate(-minor.min(remaining), rate)
        .map(Some)
        .ok_or(crate::PaymentIssue::Invalid)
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

pub struct Withdrawal {
    pub owner: i64,
    pub kind: &'static str,
    pub receipt: Option<Vec<u8>>,
    pub debit: Amount,
    pub wallet_credit: Option<Amount>,
}

impl Destination {
    pub fn withdrawal(self, actor: i64, amount: Amount) -> Option<Withdrawal> {
        if amount.atoms() <= 0 {
            return None;
        }
        let debit = Amount::from_atoms(amount.currency().clone(), -amount.atoms()).ok()?;
        let (owner, kind, receipt, wallet_credit) = match self {
            Self::Wallet => (actor, "wallet", None, Some(amount)),
            Self::Offline { owner, receipt } => (owner.get(), "offline", Some(receipt), None),
        };
        Some(Withdrawal {
            owner,
            kind,
            receipt,
            debit,
            wallet_credit,
        })
    }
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
    fn bonus_and_already_reversed_principal_do_not_reduce_the_reward_twice() {
        let base = reward_base(150, Some(100));
        let reward = rebate(base, 375).unwrap();
        let first = refund(80, base, 0, 375).unwrap().unwrap();
        let last = refund(50, base, 80, 375).unwrap().unwrap();
        assert_eq!(reward.atoms() + first.atoms() + last.atoms(), 0);
        assert!(refund(20, base, 130, 375).unwrap().is_none());
    }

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
