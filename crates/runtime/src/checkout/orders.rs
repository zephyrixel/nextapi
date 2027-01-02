use super::Channel;
use application::{
    checkout::Orders,
    write::{Failure, WriteMeta},
};
use commerce::{
    ConfirmPayment, Place, PlaceOrder,
    order::{NextAction, Order, PlacedOrder},
};
use core_types::{OrderId, UserId};
use std::sync::Arc;
use storage::{PgOrders, PgPayments};

#[derive(Clone)]
pub struct Checkout {
    pub orders: PgOrders,
    pub payments: PgPayments,
    pub channel: Option<Channel>,
    pub tasks: tokio_util::task::TaskTracker,
}

impl Orders for Checkout {
    async fn place(&self, write: WriteMeta, place: Place) -> Result<PlacedOrder, Failure> {
        let owner = place.buyer;
        let checkout = self.clone();
        let id = crate::run_tracked(&self.tasks, async move {
            let id = PlaceOrder::execute(
                &checkout.orders,
                &place,
                async |offers| checkout.orders.place(write, &place, offers).await,
                checkout.rails(),
                |id, action| super::seal(&checkout.channel.as_ref()?.sealing, id, action),
            )
            .await?;
            Ok(id)
        })
        .await?;
        let order = self.order(owner.get(), id.get()).await?;
        Ok(order.placed(self.channel.is_some()))
    }

    async fn order(&self, owner: i64, id: i64) -> Result<Order, Failure> {
        let mut order = self.orders.order(owner, id).await?.at(chrono::Utc::now());
        if let Some(action) = &mut order.next_action {
            *action = self.pending_action(id).await?;
        }
        Ok(order)
    }

    async fn cancel(&self, owner: i64, id: i64) -> Result<Order, Failure> {
        self.orders.cancel_order(owner, id).await?;
        self.order(owner, id).await
    }

    async fn confirm(&self, owner: UserId, id: OrderId) -> Result<Order, Failure> {
        ConfirmPayment::query(&self.payments, self.rails(), owner, id).await?;
        self.order(owner.get(), id.get()).await
    }
}

impl Checkout {
    fn rails(&self) -> Option<&[payments::Rail]> {
        self.channel.as_ref().map(|channel| channel.rails.as_ref())
    }

    async fn pending_action(&self, id: i64) -> Result<NextAction, Failure> {
        let (stored, awaiting_wechat) = if let Some(channel) = &self.channel
            && let Some(checkout) = self.payments.checkout(id).await?
        {
            let action = checkout
                .sealed_action
                .map(|mut sealed| super::open(&channel.sealing, id, &mut sealed))
                .transpose()?;
            (
                action,
                payments::requires_wechat_authorization(
                    checkout.quote.instance_id,
                    checkout.prepay_dispatched,
                ),
            )
        } else {
            (None, false)
        };
        Ok(commerce::order::next_action(stored, awaiting_wechat))
    }
}

pub async fn notice(
    (payments, rails): (PgPayments, Option<Arc<[payments::Rail]>>),
    (method, revision, notice): (String, Option<u64>, commerce::BoundedNotice),
) -> Result<commerce::RailReply, Failure> {
    let rails = rails.as_deref().ok_or(Failure::Missing)?;
    Ok(ConfirmPayment::notify(&payments, rails, &method, revision, notice).await?)
}
