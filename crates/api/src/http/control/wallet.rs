use crate::http::{
    error::{Error, ErrorEnvelope},
    session::User,
};
type Wallet = crate::http::Operation<core_types::UserId, ledger::reconciliation::Wallet>;
use axum::{Json, Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;
#[derive(Serialize, Deserialize, ToSchema)]
pub struct WalletView {
    pub booked: String,
    pub held: String,
    pub available: String,
    pub currency: String,
}
#[utoipa::path(get,path="/api/v2/wallet",operation_id="getWallet", tag = "commerce",responses((status=200,body=WalletView),(status="default",body=ErrorEnvelope)))]
pub async fn wallet(State(ledger): State<Wallet>, User(actor): User) -> Result<Json<WalletView>> {
    let w = ledger(actor.id.try_into()?).await?;
    Ok(Json(WalletView {
        booked: w.booked,
        held: w.held,
        available: w.available,
        currency: "USD".into(),
    }))
}

pub fn routes(wallets: Wallet) -> Router {
    Router::new().route("/wallet", get(wallet).with_state(wallets))
}
