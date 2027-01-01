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

pub fn can_extend<T: Ord>(now: T, until: T, revoked: bool) -> bool {
    !revoked && now < until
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
    pub id: core_types::SubscriptionId,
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

pub struct ListedWindow {
    pub user_id: UserId,
    pub revision: i64,
    pub revoked: bool,
    pub id: SubscriptionId,
    pub group_id: GroupId,
    pub valid_until: chrono::DateTime<chrono::Utc>,
    pub timezone: String,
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
