#[derive(Clone, Copy)]
pub enum State {
    Retired,
    Expired,
    Exhausted,
    Scheduled,
    Active,
}

impl State {
    pub fn at<T: Ord>(now: T, start: T, end: T, retired: bool, used: i32, limit: i32) -> Self {
        if retired {
            Self::Retired
        } else if now >= end {
            Self::Expired
        } else if used >= limit {
            Self::Exhausted
        } else if now < start {
            Self::Scheduled
        } else {
            Self::Active
        }
    }

    pub fn eligible(self, restriction: Option<&str>, domain: &str) -> bool {
        matches!(self, Self::Active) && restriction.is_none_or(|required| required == domain)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Retired => "retired",
            Self::Expired => "expired",
            Self::Exhausted => "exhausted",
            Self::Scheduled => "scheduled",
            Self::Active => "active",
        }
    }
}

pub fn valid_terms<T: Ord>(start: T, end: T, limit: i32, reward: &core_types::Amount) -> bool {
    start < end && limit > 0 && reward.atoms() > 0
}

#[cfg(test)]
mod tests {
    use super::State;

    #[test]
    fn redemption_uses_half_open_dates_and_the_current_remaining_quota() {
        for (now, used, domain, expected) in [
            (9, 0, "example.org", false),
            (10, 0, "example.org", true),
            (10, 1, "example.org", false),
            (10, 0, "other.org", false),
            (20, 0, "example.org", false),
        ] {
            assert_eq!(
                State::at(now, 10, 20, false, used, 1).eligible(Some("example.org"), domain),
                expected
            );
        }
    }
}
