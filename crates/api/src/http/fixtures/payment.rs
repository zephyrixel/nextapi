use crate::http::{Operation, error::Error, session::User, write::id};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::post,
};
use commerce::top_up::Payment;
use serde::{Deserialize, Serialize};

type Issue = Operation<(i64, i64), (Payment, String)>;
type Receive = Operation<(Payment, String, String), ()>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimulatedNotice {
    pub order_id: String,
    pub instance_id: String,
    pub transaction_id: String,
    pub minor_units: String,
    pub currency: String,
    pub proof: String,
}

pub fn order_routes(issue: Issue) -> Router {
    Router::new().route("/orders/{id}/notice", post(issue_notice).with_state(issue))
}

async fn issue_notice(
    State(issue): State<Issue>,
    User(actor): User,
    Path(order): Path<i64>,
) -> Result<Json<SimulatedNotice>, Error> {
    let (payment, proof) = issue((actor.id, order)).await?;
    Ok(Json(SimulatedNotice {
        order_id: order.to_string(),
        instance_id: payment.instance.to_string(),
        transaction_id: payment.transaction.to_string(),
        minor_units: payment.minor.to_string(),
        currency: "USD".into(),
        proof,
    }))
}

pub fn notice_routes(receive: Receive) -> Router {
    Router::new().route(
        "/payments/simulated/notify",
        post(receive_notice)
            .with_state(receive)
            .layer(DefaultBodyLimit::max(2048)),
    )
}

async fn receive_notice(
    State(receive): State<Receive>,
    Json(notice): Json<SimulatedNotice>,
) -> Result<StatusCode, Error> {
    let payment = Payment {
        order: id(&notice.order_id)?.try_into()?,
        instance: id(&notice.instance_id)?,
        transaction: id(&notice.transaction_id)?,
        minor: id(&notice.minor_units)?,
    };
    receive((payment, notice.proof, notice.currency)).await?;
    Ok(StatusCode::NO_CONTENT)
}
