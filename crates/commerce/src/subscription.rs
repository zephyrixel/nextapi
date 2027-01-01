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
