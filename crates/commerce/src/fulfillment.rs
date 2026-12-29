use core_types::{ItemId, OrderId, SettlementId};
use ledger::{Benefit, PostingPlan};

pub enum FulfillmentState {
    Pending,
    PausedForRefund,
    Granted(SettlementId),
    Failed,
    Review,
}

pub struct Fulfillment {
    pub order: OrderId,
    pub item: ItemId,
    pub benefit: Benefit,
    pub state: FulfillmentState,
}

pub struct Fulfill {
    pub order: OrderId,
    pub generation: u64,
    pub operation: u64,
}

pub struct Fulfilled {
    pub order: OrderId,
    pub items: Vec<Fulfillment>,
}

pub enum FulfillError {
    NotPaid,
    RefundPending,
    Stale,
    InvalidBenefit,
    CommitUnknown,
    Unavailable,
}

pub fn plan(_item: &Fulfillment) -> Result<PostingPlan, FulfillError> {
    todo!()
}
