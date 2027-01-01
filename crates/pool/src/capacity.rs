pub const INITIAL_USER_CAPACITY: i32 = 4;
pub const INITIAL_USER_RPM: i32 = 120;

pub fn valid_member_limits(capacity: Option<i32>, rpm: Option<i32>) -> bool {
    capacity.is_none_or(|value| (0..=10_000).contains(&value)) && rpm.is_none_or(|value| value > 0)
}
