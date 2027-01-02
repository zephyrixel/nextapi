pub const MAX_USER_CAPACITY: i32 = 10_000;
pub const INITIAL_USER_CAPACITY: i32 = 4;
pub const INITIAL_USER_RPM: i32 = 120;

/// Group overrides allow zero. A member-wide RPM limit must stay positive.
pub const GROUP_RPM: std::ops::RangeInclusive<i32> = 0..=1_000_000;

pub fn valid_member_limits(capacity: Option<i32>, rpm: Option<i32>) -> bool {
    capacity.is_none_or(|value| (0..=MAX_USER_CAPACITY).contains(&value))
        && rpm.is_none_or(|value| value > 0)
}

#[derive(Clone, Copy)]
pub enum Admission {
    First,
    Switch,
}

impl Admission {
    pub fn needs_user_capacity(self) -> bool {
        matches!(self, Self::First)
    }

    pub fn charges_membership(self) -> bool {
        matches!(self, Self::First)
    }
}
