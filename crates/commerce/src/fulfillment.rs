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

pub fn plan(item: &Fulfillment) -> Result<PostingPlan, FulfillError> {
    match item.state {
        FulfillmentState::PausedForRefund => return Err(FulfillError::RefundPending),
        FulfillmentState::Pending | FulfillmentState::Failed => {}
        _ => return Err(FulfillError::Stale),
    }
    ledger::grant(
        ledger::GrantSource::Order {
            order: item.order,
            item: item.item,
        },
        item.benefit.clone(),
    )
    .map_err(|_| FulfillError::InvalidBenefit)
}
