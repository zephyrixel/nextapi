use core_types::{Amount, GroupId, SubscriptionId, UserId};

/// An active term renews from its end. A revoked term can only restart after it expires.
pub fn grant_start<T: Ord + Copy>(
    now: T,
    requested_zone: &str,
    current: Option<(&str, T, bool)>,
) -> Option<T> {
    match current {
        Some((zone, _, _)) if zone != requested_zone => None,
        Some((_, until, true)) if until > now => None,
        Some((_, until, _)) => Some(now.max(until)),
        None => Some(now),
    }
}

/// Administrative extension copies the last generation. An expired or
/// revoked subscription needs a new grant instead.
pub fn extension_start<T: Ord>(now: T, until: T, revoked: bool) -> Option<T> {
    (!revoked && now < until).then_some(until)
}

pub fn can_set_revoked<T: Ord>(now: T, until: T, current: bool, requested: bool) -> bool {
    now < until && current != requested
}

pub struct Summary {
    pub dimension: String,
    pub plans: i64,
    pub ceiling: String,
    pub used: String,
    pub held: String,
}

pub struct Detail {
    pub id: SubscriptionId,
    pub user_id: core_types::UserId,
    pub group_id: core_types::GroupId,
    pub revision: i64,
    pub valid_until: chrono::DateTime<chrono::Utc>,
    pub revoked: bool,
    pub timezone: String,
    pub windows: Vec<Window>,
}

pub struct Window {
    pub dimension: String,
    pub starts_at: chrono::DateTime<chrono::Utc>,
    pub ends_at: chrono::DateTime<chrono::Utc>,
    pub ceiling: String,
    pub used: String,
    pub held: String,
}

pub struct Grant {
    pub user: UserId,
    pub group: GroupId,
    pub days: i32,
    pub timezone: String,
    pub daily: Amount,
    pub weekly: Option<Amount>,
    pub monthly: Option<Amount>,
}
impl Grant {
    pub fn voucher(user: UserId, group: GroupId, days: i32, amount: Amount) -> Self {
        Self {
            user,
            group,
            days,
            timezone: "UTC".into(),
            daily: amount,
            weekly: None,
            monthly: None,
        }
    }

    pub fn windows(&self) -> Option<Vec<ledger::SubscriptionWindow<'_>>> {
        ledger::subscription_windows(
            self.days,
            &self.daily,
            self.weekly.as_ref(),
            self.monthly.as_ref(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renewal_preserves_active_time_and_restarts_expired_revocations() {
        assert_eq!(grant_start(10, "UTC", Some(("UTC", 11, false))), Some(11));
        assert_eq!(grant_start(10, "UTC", Some(("UTC", 11, true))), None);
        assert_eq!(grant_start(10, "UTC", Some(("UTC", 10, true))), Some(10));
        assert_eq!(grant_start(10, "UTC", Some(("Asia/Tokyo", 9, false))), None);
    }
}
