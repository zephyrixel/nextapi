use core_types::{GroupId, UserId};

pub struct VoucherOffer<'a> {
    pub digest: &'a [u8],
    pub beneficiary: Option<UserId>,
    pub amount: core_types::Amount,
    pub expires: chrono::DateTime<chrono::Utc>,
    pub registration_only: bool,
    pub concurrency: Option<i32>,
    pub group_id: Option<GroupId>,
    pub days: Option<i32>,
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

pub fn valid_issue(
    registration_only: bool,
    beneficiary: bool,
    group: bool,
    days: Option<i32>,
    concurrency: Option<i32>,
    amount: &str,
) -> bool {
    !(registration_only && (beneficiary || concurrency.is_some() || days.is_some()))
        && group == days.is_some()
        && days.is_none_or(|count| (1..=366).contains(&count))
        && concurrency.is_none_or(|count| {
            days.is_none() && (1..=1000).contains(&count) && count.to_string() == amount
        })
}

pub const BATCH_SIZE: std::ops::RangeInclusive<usize> = 1..=100;
pub const CODE_LENGTH: usize = 64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrency_uses_the_exact_count_and_excludes_subscription_terms() {
        let valid = |amount, days: Option<i32>| {
            valid_issue(false, false, days.is_some(), days, Some(3), amount)
        };
        assert!(valid("3", None));
        assert!(!valid("3.0", None));
        assert!(!valid("4", None));
        assert!(!valid("3", Some(1)));
    }
}
