use crate::http::{error::Error, session::User, write::id};
use application::write::Failure;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::post,
};
use commerce::top_up::Payment;
use serde::{Deserialize, Serialize};
use std::future::Future;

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

pub fn order_routes<F, Fut>(issue: F) -> Router
where
    F: Fn(i64, i64) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<(Payment, String), Failure>> + Send + 'static,
{
    Router::new().route(
        "/orders/{id}/notice",
        post(issue_notice::<F, Fut>).with_state(issue),
    )
}

async fn issue_notice<F, Fut>(
    State(issue): State<F>,
    User(actor): User,
    Path(order): Path<i64>,
) -> Result<Json<SimulatedNotice>, Error>
where
    F: Fn(i64, i64) -> Fut + Send + Sync,
    Fut: Future<Output = Result<(Payment, String), Failure>> + Send,
{
    let (payment, proof) = issue(actor.id, order).await?;
    Ok(Json(SimulatedNotice {
        order_id: order.to_string(),
        instance_id: payment.instance.to_string(),
        transaction_id: payment.transaction.to_string(),
        minor_units: payment.minor.to_string(),
        currency: "USD".into(),
        proof,
    }))
}

pub fn notice_routes<F, Fut>(receive: F) -> Router
where
    F: Fn(Payment, String, String) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<(), Failure>> + Send + 'static,
{
    Router::new().route(
        "/payments/simulated/notify",
        post(receive_notice::<F, Fut>)
            .with_state(receive)
            .layer(DefaultBodyLimit::max(2048)),
    )
}

async fn receive_notice<F, Fut>(
    State(receive): State<F>,
    Json(notice): Json<SimulatedNotice>,
) -> Result<StatusCode, Error>
where
    F: Fn(Payment, String, String) -> Fut + Send + Sync,
    Fut: Future<Output = Result<(), Failure>> + Send,
{
    let payment = Payment {
        order: id(&notice.order_id)?.try_into()?,
        instance: id(&notice.instance_id)?,
        transaction: id(&notice.transaction_id)?,
        minor: id(&notice.minor_units)?,
    };
    receive(payment, notice.proof, notice.currency).await?;
    Ok(StatusCode::NO_CONTENT)
}
