use core_types::{GroupId, UserId};

pub struct VoucherOffer<'a> {
    pub digest: &'a [u8],
    pub beneficiary: Option<UserId>,
    pub amount: core_types::Amount,
    pub expires: chrono::DateTime<chrono::Utc>,
    pub registration_only: bool,
    pub benefit: Benefit,
}

pub struct VoucherRecord {
    pub registration_only: bool,
    pub concurrency: Option<i32>,
    pub group_id: Option<i64>,
    pub days: Option<i32>,
    pub id: i64,
    pub value: String,
    pub beneficiary: Option<i64>,
    pub redeemed_by: Option<i64>,
    pub redeemed_at: Option<chrono::DateTime<chrono::Utc>>,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub state: String,
}

pub struct VoucherCounts {
    pub total: i64,
    pub used: i64,
    pub revoked: i64,
    pub expired: i64,
}

pub enum Benefit {
    Capacity(i32),
    Subscription { group: GroupId, days: i32 },
    Wallet,
}

impl Benefit {
    /// A historical grant keeps the terms recorded at issue time.
    pub fn from_terms(
        capacity: Option<i32>,
        group: Option<GroupId>,
        days: Option<i32>,
    ) -> Option<Self> {
        match (capacity, group, days) {
            (Some(delta), None, None) => Some(Self::Capacity(delta)),
            (None, Some(group), Some(days)) => Some(Self::Subscription { group, days }),
            (None, None, None) => Some(Self::Wallet),
            _ => None,
        }
    }

    pub fn issue(
        registration_only: bool,
        beneficiary: Option<UserId>,
        group: Option<GroupId>,
        days: Option<i32>,
        concurrency: Option<i32>,
        amount: &str,
    ) -> Option<Self> {
        let benefit = Self::from_terms(concurrency, group, days)?;
        if registration_only && (beneficiary.is_some() || !matches!(benefit, Self::Wallet)) {
            return None;
        }
        match benefit {
            Self::Capacity(n) if !(1..=1000).contains(&n) || n.to_string() != amount => None,
            Self::Subscription { days, .. }
                if !ledger::windows::SUBSCRIPTION_DAYS.contains(&days) =>
            {
                None
            }
            _ => Some(benefit),
        }
    }
}

pub const BATCH_SIZE: std::ops::RangeInclusive<usize> = 1..=100;
pub const CODE_LENGTH: usize = 64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrency_uses_the_exact_count_and_excludes_subscription_terms() {
        let valid = |amount, days: Option<i32>| {
            Benefit::issue(
                false,
                None,
                days.map(|_| GroupId::try_from(1).unwrap()),
                days,
                Some(3),
                amount,
            )
            .is_some()
        };
        assert!(valid("3", None));
        assert!(!valid("3.0", None));
        assert!(!valid("4", None));
        assert!(!valid("3", Some(1)));
    }
}
