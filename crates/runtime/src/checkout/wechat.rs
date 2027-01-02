use application::write::Failure;
use commerce::{PayerRail, PlaceOrder};
use payments::Rail;
use rand::{Rng, rngs::OsRng};
use sha2::{Digest, Sha256};
use storage::{PgIdentity, PgOrders, PgPayments};

use super::Channel;
use crate::sealing::Sealer;

#[derive(Clone)]
pub struct Checkout {
    pub orders: PgOrders,
    pub payments: PgPayments,
    pub identity: PgIdentity,
    pub channel: Option<Channel>,
    pub tasks: tokio_util::task::TaskTracker,
}

impl application::checkout::BrowserCheckout for Checkout {
    async fn start(
        &self,
        user: i64,
        order: i64,
        session: Option<Vec<u8>>,
    ) -> Result<application::checkout::Authorization, Failure> {
        self.orders.order(user, order).await?;
        let (rail, _) = self.original(order).await?;
        let state = hex::encode(OsRng.r#gen::<[u8; 32]>());
        let browser = hex::encode(OsRng.r#gen::<[u8; 32]>());
        let url = rail.wechat_url(&state).map_err(|_| Failure::Denied)?;
        let session = session.ok_or(Failure::Authentication)?;
        self.payments
            .begin_wechat(
                order,
                &session,
                &Sha256::digest(state),
                &Sha256::digest(&browser),
            )
            .await?;
        Ok(application::checkout::Authorization { url, browser })
    }

    async fn finish(&self, callback: application::checkout::Callback) -> Result<i64, Failure> {
        let (id, session) = self
            .payments
            .take_wechat(
                &callback.state,
                &callback.browser,
                callback.session.as_deref(),
            )
            .await?;
        let actor = self.identity.load(&session).await?;
        self.orders.order(actor.id, id).await?;
        if let Some(code) = callback.code {
            let checkout = self.clone();
            crate::run_tracked(&self.tasks, async move {
                let (rail, sealing) = checkout.original(id).await?;
                PlaceOrder::prepay(
                    &checkout.orders,
                    rail,
                    id.try_into().map_err(|_| Failure::Invalid)?,
                    &code,
                    &session,
                    |id, action| super::seal(sealing, id, action),
                )
                .await?;
                Ok(())
            })
            .await?;
        }
        Ok(id)
    }
}

impl Checkout {
    async fn original(&self, order: i64) -> Result<(&Rail, &Sealer), Failure> {
        let checkout = self
            .payments
            .checkout(order)
            .await?
            .ok_or(Failure::Missing)?;
        let channel = self.channel.as_ref().ok_or(Failure::Missing)?;
        let rail = commerce::original(channel.rails.as_ref(), &checkout.quote)
            .map_err(storage::StorageError::from)?;
        Ok((rail, &channel.sealing))
    }
}
