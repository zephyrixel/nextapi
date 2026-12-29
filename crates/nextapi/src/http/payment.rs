use super::{
    common::*,
    dto::{ErrorCode, SimulatedNotice},
};

pub async fn receive(
    State(app): State<Services>,
    Json(notice): Json<SimulatedNotice>,
) -> Result<StatusCode> {
    let order = core_types::OrderId::try_from(id(&notice.order_id)?)
        .map_err(|_| ErrorCode::InvalidInput)?;
    let payment = commerce::top_up::Payment {
        order,
        instance: id(&notice.instance_id)?,
        transaction: id(&notice.transaction_id)?,
        minor: id(&notice.minor_units)?,
    };
    if notice.currency != "USD" || !app.rail.verify_notice(payment, &notice.proof) {
        return Err(ErrorCode::Forbidden);
    }
    app.store.confirm(payment).await?;
    Ok(StatusCode::NO_CONTENT)
}
