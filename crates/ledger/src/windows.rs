use core_types::{AccountId, Amount, GrantId, GroupId, InstantUtc, Period, SubscriptionId, UserId};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub reference: WindowRef,
    pub timezone: String,
    pub anchor: InstantUtc,
    pub valid: Period,
    pub limit: Amount,
    pub used: Amount,
    pub held: Amount,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscription {
    pub root: SubscriptionId,
    pub user: UserId,
    pub group: GroupId,
    pub valid: Period,
    pub timezone: String,
    pub anchor: InstantUtc,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wallet {
    pub owner: UserId,
    pub balance: Amount,
    pub held: Amount,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entitlements {
    /// Database time sampled after locks are acquired.
    pub at: InstantUtc,
    pub wallet: Option<Wallet>,
    pub subscription: Option<Subscription>,
    pub windows: Vec<Window>,
}
