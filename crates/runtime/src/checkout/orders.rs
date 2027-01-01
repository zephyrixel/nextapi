use super::Channel;
use application::{
    checkout::{Order, Orders, PlacedOrder},
    write::{Failure, WriteMeta},
};
use commerce::{
    CheckoutAction, ConfirmPayment, OrderState, Place, PlaceOrder,
    order::{NextAction, Summary},
};
use core_types::{OrderId, UserId};
use storage::{PgOrders, PgPayments, StorageError};

#[derive(Clone)]
pub struct Checkout {
    pub orders: PgOrders,
    pub payments: PgPayments,
    pub channel: Option<Channel>,
}

impl Orders for Checkout {
    async fn place(&self, write: WriteMeta, place: Place<'_>) -> Result<PlacedOrder, Failure> {
        let id = PlaceOrder::execute(
            &self.orders,
            place,
            async |offers| self.orders.place(write, place, offers).await,
            self.rails(),
            |id, action| super::seal(&self.channel.as_ref()?.sealing, id, action),
        )
        .await?;
        let order = self.order(place.buyer.get(), id.get()).await?;
        let pending_external_action = self.channel.is_some()
            && order
                .next_action
                .as_ref()
                .is_some_and(NextAction::is_pending);
        Ok(PlacedOrder {
            order,
            pending_external_action,
        })
    }

    async fn order(&self, owner: i64, id: i64) -> Result<Order, Failure> {
        let summary: Summary = self.orders.order(owner, id).await?.into();
        let state = summary.state(chrono::Utc::now());
        let next_action = if state == OrderState::Pending {
            Some(self.pending_action(id).await?)
        } else {
            None
        };
        Ok(Order {
            summary,
            state,
            next_action,
        })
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
                .map(|mut sealed| {
                    super::open(&channel.sealing, id, &mut sealed).map(NextAction::from)
                })
                .transpose()
                .map_err(|error| match error {
                    crate::Error::InvalidInput => Failure::Invalid,
                    _ => Failure::Unavailable,
                })?;
            (
                action,
                payments::requires_wechat_authorization(
                    checkout.quote.instance_id,
                    checkout.prepay_dispatched_at.is_some(),
                ),
            )
        } else {
            (None, false)
        };
        Ok(commerce::order::next_action(stored, awaiting_wechat))
    }
}

impl From<super::StoredAction> for NextAction {
    fn from(action: super::StoredAction) -> Self {
        use super::StoredAction as Stored;
        let action = match action {
            Stored::QrCode { value } => CheckoutAction::QrCode(value),
            Stored::Redirect { url } => CheckoutAction::Redirect(url),
            Stored::Component { reference } => CheckoutAction::Component { reference },
            Stored::WechatAuthorization => return Self::WechatAuthorization,
            Stored::WechatBridge {
                app_id,
                timestamp,
                nonce,
                package,
                signature,
            } => CheckoutAction::WechatBridge(commerce::Bridge {
                app_id,
                timestamp,
                nonce,
                package,
                signature,
            }),
            Stored::Pending => CheckoutAction::Pending,
        };
        Self::Checkout(action)
    }
}

pub async fn notice(
    payments: &PgPayments,
    rails: Option<&[payments::Rail]>,
    method: &str,
    revision: Option<u64>,
    notice: commerce::BoundedNotice,
) -> Result<commerce::RailReply, Failure> {
    let rails = rails.ok_or(Failure::Missing)?;
    ConfirmPayment::notify(payments, rails, method, revision, notice)
        .await
        .map_err(|error: StorageError| error.into())
}
