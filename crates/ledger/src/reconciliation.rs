use core_types::{AccountId, GrantId, PlatformId};

pub struct BalanceCheck {
    pub owner_id: i64,
    pub booked: String,
    pub held: String,
    pub expected_booked: String,
    pub expected_held: String,
    pub matched: bool,
}

pub struct WindowCheck {
    pub id: i64,
    pub scope_kind: String,
    pub dimension: String,
    pub used: String,
    pub held: String,
    pub expected_used: String,
    pub expected_held: String,
    pub matched: bool,
}

pub enum LimitScope {
    Invocation(GrantId),
    Account(AccountId),
    Platform(PlatformId),
}

pub struct Wallet {
    pub booked: String,
    pub held: String,
    pub available: String,
}
