use crate::{Entitlements, Funding, WindowRef};
use core_types::{Amount, CallId, InstantUtc, ItemId};

pub struct Demand {
    pub funding: Funding,
    pub required: Amount,
    pub already_held: Amount,
    pub windows: Vec<WindowRef>,
}

pub struct HoldLine {
    pub window: WindowRef,
    pub delta: Amount,
}

pub struct HoldPlan {
    pub funding: Funding,
    pub additional: Amount,
    pub lines: Vec<HoldLine>,
}

pub enum HoldState {
    Reserved,
    Settled,
    Released,
    UnderReview,
}

pub struct Hold {
    pub call: CallId,
    pub item: Option<ItemId>,
    pub state: HoldState,
    pub plan: HoldPlan,
    pub review_at: InstantUtc,
    pub generation: u64,
}

pub enum Limit {
    InsufficientFunds,
    WindowExhausted(WindowRef),
    Expired,
    InvalidAmount,
    MissingEntitlement,
}

pub fn reserve(_snapshot: &Entitlements, _demand: Demand) -> Result<HoldPlan, Limit> {
    todo!()
}
