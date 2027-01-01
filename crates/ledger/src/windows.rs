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

pub struct SubscriptionWindow<'a> {
    pub dimension: &'static str,
    pub ceiling: &'a core_types::Amount,
    pub step_days: Option<i32>,
    pub local_midnight: bool,
}

pub fn subscription_windows<'a>(
    days: i32,
    daily: &'a core_types::Amount,
    weekly: Option<&'a core_types::Amount>,
    monthly: Option<&'a core_types::Amount>,
) -> Option<Vec<SubscriptionWindow<'a>>> {
    let terms = [
        ("daily", Some(daily), 1),
        ("weekly", weekly, 7),
        ("monthly", monthly, 30),
    ];
    if !(1..=366).contains(&days)
        || terms
            .iter()
            .filter_map(|(_, amount, _)| *amount)
            .any(|amount| amount.atoms() <= 0)
    {
        return None;
    }
    Some(
        terms
            .into_iter()
            .filter_map(|(dimension, amount, step)| {
                Some(SubscriptionWindow {
                    dimension,
                    ceiling: amount?,
                    step_days: (days > 1).then_some(step),
                    local_midnight: step == 1,
                })
            })
            .collect(),
    )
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
