use core_types::{GroupId, SubscriptionId, UserId};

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

/// Periods are shared by admission and set-based usage projections.
pub const HARD_PERIODS: [(&str, i32); 3] = [("5h", 5), ("day", 24), ("week", 168)];

pub fn hard_hours(dimension: &str) -> Option<i32> {
    HARD_PERIODS
        .iter()
        .find(|(name, _)| dimension == *name)
        .map(|(_, hours)| *hours)
}

/// Hard budgets are fixed-duration windows, including daily and weekly budgets.
pub fn hard_window(dimension: &str, anchor: i64, at: i64) -> Option<(i64, i64)> {
    let span = i64::from(hard_hours(dimension)?) * 3_600_000_000;
    let offset = at.checked_sub(anchor)?.div_euclid(span);
    let start = anchor.checked_add(offset.checked_mul(span)?)?;
    Some((start, start.checked_add(span)?))
}

pub const SUBSCRIPTION_DAYS: std::ops::RangeInclusive<i32> = 1..=366;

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
    if !SUBSCRIPTION_DAYS.contains(&days)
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
