use super::PgStore;
use commerce::{
    Confirm, Confirmation, Fulfill, FulfillError, Fulfilled, OrderError, Orders, Place, Placed,
    PrepareRefund, RefundError, RefundPlan, RefundState, ResolveRefund,
};

impl Orders for PgStore {
    async fn place(&self, _cmd: Place) -> Result<Placed, OrderError> {
        todo!()
    }

    async fn confirm(&self, _cmd: Confirm) -> Result<Confirmation, OrderError> {
        todo!()
    }

    async fn fulfill(&self, _cmd: Fulfill) -> Result<Fulfilled, FulfillError> {
        todo!()
    }

    async fn prepare_refund(&self, _cmd: PrepareRefund) -> Result<RefundPlan, RefundError> {
        todo!()
    }

    async fn resolve_refund(&self, _cmd: ResolveRefund) -> Result<RefundState, RefundError> {
        todo!()
    }
}
