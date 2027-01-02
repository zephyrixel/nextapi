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

pub struct Offer {
    pub label: String,
    pub domain: Option<String>,
    pub reward: core_types::Amount,
    pub starts_at: chrono::DateTime<chrono::Utc>,
    pub ends_at: chrono::DateTime<chrono::Utc>,
    pub use_limit: i32,
}

impl Offer {
    pub fn valid(&self) -> bool {
        self.starts_at < self.ends_at
            && self.use_limit > 0
            && self.reward.atoms() > 0
            && !self.label.chars().any(char::is_control)
            && (1..=128).contains(&self.label.trim().len())
    }
}

pub struct Campaign {
    pub id: i64,
    pub revision: i64,
    pub label: String,
    pub domain: Option<String>,
    pub reward: String,
    pub starts_at: chrono::DateTime<chrono::Utc>,
    pub ends_at: chrono::DateTime<chrono::Utc>,
    pub use_limit: i32,
    pub used: i32,
    pub state: State,
}

impl Campaign {
    pub fn reward_for(self, domain: &str) -> Option<String> {
        self.state
            .eligible(self.domain.as_deref(), domain)
            .then_some(self.reward)
    }
}

pub struct Award {
    pub id: i64,
    pub user_id: i64,
    pub revision: i64,
    pub settlement_id: i64,
    pub reward: String,
    pub used_at: chrono::DateTime<chrono::Utc>,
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
