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
