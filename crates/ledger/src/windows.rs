use core_types::{AccountId, GrantId, GroupId, InstantUtc, SubscriptionId, UserId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Funding {
    Wallet(UserId),
    Subscription {
        user: UserId,
        group: GroupId,
        root: SubscriptionId,
    },
    MeterOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    User(UserId),
    Invocation(GrantId),
    Platform(String),
    Account(AccountId),
    Subscription(SubscriptionId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowKind {
    CalendarDay,
    SevenDays,
    ThirtyDays,
    Lifetime,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuotaDimension {
    CustomerCharge,
    PlatformCharge,
    AccountCost,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRef {
    pub subject: Subject,
    pub dimension: QuotaDimension,
    pub kind: WindowKind,
    pub start: InstantUtc,
    pub generation: u64,
}

/// Hard budgets are fixed-duration windows, including daily and weekly budgets.
pub fn hard_window(dimension: &str, anchor: i64, at: i64) -> Option<(i64, i64)> {
    let hours = match dimension {
        "5h" => 5,
        "day" => 24,
        _ => 168,
    };
    let span = hours * 3_600_000_000_i64;
    let offset = at.checked_sub(anchor)?.div_euclid(span);
    let start = anchor.checked_add(offset.checked_mul(span)?)?;
    Some((start, start.checked_add(span)?))
}

/// Subscription allowances must cover a supported local-calendar duration.
pub fn valid_subscription(days: i32, allowances: &[Option<&core_types::Amount>]) -> bool {
    (1..=366).contains(&days) && allowances.iter().flatten().all(|amount| amount.atoms() > 0)
}

#[cfg(test)]
mod hard_window_tests {
    use super::hard_window;

    #[test]
    fn fixed_windows_floor_before_the_anchor() {
        let span = 18_000_000_000;
        assert_eq!(hard_window("5h", 1, 0), Some((1 - span, 1)));
        assert_eq!(hard_window("5h", 1, 1), Some((1, 1 + span)));
    }
}
