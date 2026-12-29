use crate::{
    Confirm, Confirmation, Fulfill, FulfillError, Fulfilled, OrderPlan, PrepareRefund, RefundError,
    RefundPlan, RefundState, ResolveRefund,
};
use core_types::{InstantUtc, OrderId};

pub enum OrderState {
    Pending,
    Cancelled,
    Expired,
    Paid { receipt: crate::Receipt, late: bool },
    UnderReview,
}

pub struct Order {
    pub id: OrderId,
    pub terms: OrderPlan,
    pub created_at: InstantUtc,
    pub state: OrderState,
    pub generation: u64,
}

pub struct Place {
    pub operation: u64,
    pub plan: OrderPlan,
    pub authority_revision: u64,
}

pub enum Placed {
    New(Box<Order>),
    Existing(OrderId),
    PendingConfirmation(OrderId),
}

pub enum OrderError {
    Denied,
    Conflict,
    Stale,
    Limit,
    Unavailable,
    CommitUnknown,
}

pub trait Orders: Send + Sync {
    fn place(&self, cmd: Place) -> impl Future<Output = Result<Placed, OrderError>> + Send;
    fn confirm(
        &self,
        cmd: Confirm,
    ) -> impl Future<Output = Result<Confirmation, OrderError>> + Send;
    fn fulfill(&self, cmd: Fulfill)
    -> impl Future<Output = Result<Fulfilled, FulfillError>> + Send;
    fn prepare_refund(
        &self,
        cmd: PrepareRefund,
    ) -> impl Future<Output = Result<RefundPlan, RefundError>> + Send;
    fn resolve_refund(
        &self,
        cmd: ResolveRefund,
    ) -> impl Future<Output = Result<RefundState, RefundError>> + Send;
}
