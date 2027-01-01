use crate::write::Failure;
use std::future::Future;

pub struct Authorization {
    pub url: String,
    pub browser: String,
}

pub struct Callback {
    pub state: Vec<u8>,
    pub browser: Vec<u8>,
    pub session: Option<Vec<u8>>,
    pub code: Option<String>,
}

pub trait BrowserCheckout: Clone + Send + Sync + 'static {
    fn start(
        &self,
        user: i64,
        order: i64,
        session: Option<Vec<u8>>,
    ) -> impl Future<Output = Result<Authorization, Failure>> + Send;
    fn finish(&self, callback: Callback) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait Products: Clone + Send + Sync + 'static {
    fn publications(
        &self,
    ) -> impl Future<Output = Result<Vec<commerce::Publication>, Failure>> + Send;
    fn publish_product(
        &self,
        write: crate::write::AuthenticatedWrite,
        publication: commerce::Publication,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub struct Order {
    pub summary: commerce::order::Summary,
    pub state: commerce::OrderState,
    pub next_action: Option<commerce::order::NextAction>,
}

pub struct PlacedOrder {
    pub order: Order,
    pub pending_external_action: bool,
}

pub trait Orders: Clone + Send + Sync + 'static {
    fn place(
        &self,
        write: crate::write::WriteMeta,
        place: commerce::Place<'_>,
    ) -> impl Future<Output = Result<PlacedOrder, Failure>> + Send;
    fn order(&self, owner: i64, id: i64) -> impl Future<Output = Result<Order, Failure>> + Send;
    fn cancel(&self, owner: i64, id: i64) -> impl Future<Output = Result<Order, Failure>> + Send;
    fn confirm(
        &self,
        owner: core_types::UserId,
        id: core_types::OrderId,
    ) -> impl Future<Output = Result<Order, Failure>> + Send;
}

pub trait ManageOrders: Clone + Send + Sync + 'static {
    fn orders(
        &self,
        actor: &access::Actor,
        query: commerce::order::Query,
    ) -> impl Future<Output = Result<Vec<commerce::order::Summary>, Failure>> + Send;
    fn restore_fulfillment(
        &self,
        actor: &access::Actor,
        write: crate::write::WriteMeta,
        order: i64,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait RefundRequests: Clone + Send + Sync + 'static {
    fn request(
        &self,
        actor: &access::Actor,
        write: crate::write::WriteMeta,
        request: commerce::RefundApplication,
    ) -> impl Future<Output = Result<core_types::RefundId, Failure>> + Send;
    fn pending_refunds(
        &self,
        actor: &access::Actor,
        order: i64,
    ) -> impl Future<Output = Result<Vec<commerce::refund::Pending>, Failure>> + Send;
}

pub trait ApproveRefund: Clone + Send + Sync + 'static {
    fn approve(
        &self,
        actor: &access::Actor,
        write: crate::write::WriteMeta,
        approval: commerce::Approval,
    ) -> impl Future<Output = Result<core_types::RefundId, Failure>> + Send;
}
