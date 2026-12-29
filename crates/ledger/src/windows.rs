use core_types::{AccountId, Amount, GrantId, GroupId, InstantUtc, Period, SubscriptionId, UserId};

#[derive(Eq, PartialEq)]
pub enum Funding {
    Wallet(UserId),
    Subscription {
        user: UserId,
        group: GroupId,
        root: SubscriptionId,
    },
    MeterOnly,
}

pub enum Subject {
    User(UserId),
    Invocation(GrantId),
    Platform(String),
    Account(AccountId),
    Subscription(SubscriptionId),
}

pub enum WindowKind {
    CalendarDay,
    SevenDays,
    ThirtyDays,
    Lifetime,
}

pub enum QuotaDimension {
    CustomerCharge,
    PlatformCharge,
    AccountCost,
}

pub struct WindowRef {
    pub subject: Subject,
    pub dimension: QuotaDimension,
    pub kind: WindowKind,
    pub start: InstantUtc,
    pub generation: u64,
}

pub struct Window {
    pub reference: WindowRef,
    pub timezone: String,
    pub anchor: InstantUtc,
    pub valid: Period,
    pub limit: Amount,
    pub used: Amount,
    pub held: Amount,
}

pub struct Subscription {
    pub root: SubscriptionId,
    pub user: UserId,
    pub group: GroupId,
    pub valid: Period,
    pub timezone: String,
    pub anchor: InstantUtc,
    pub generation: u64,
}

pub struct Wallet {
    pub owner: UserId,
    pub balance: Amount,
    pub held: Amount,
    pub revision: u64,
}

pub struct Entitlements {
    /// Database time sampled after locks are acquired.
    pub at: InstantUtc,
    pub wallet: Option<Wallet>,
    pub subscription: Option<Subscription>,
    pub windows: Vec<Window>,
}
