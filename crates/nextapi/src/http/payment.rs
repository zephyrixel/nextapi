#[cfg(feature = "fixtures")]
use commerce::ConfirmPayment;
use commerce::{PayerRail, PlaceOrder};
use payments::Rail;

use super::{common::*, dto::ErrorCode};

#[cfg(feature = "fixtures")]
pub async fn receive(
    State(simulator): State<Option<std::sync::Arc<payments::simulated::Simulated>>>,
    State(payments): State<storage::PgPayments>,
    Json(notice): Json<super::dto::SimulatedNotice>,
) -> Result<StatusCode> {
    let Some(rail) = simulator else {
        return Err(ErrorCode::NotFound);
    };
    let order = core_types::OrderId::try_from(id(&notice.order_id)?)
        .map_err(|_| ErrorCode::InvalidInput)?;
    let payment = commerce::top_up::Payment {
        order,
        instance: id(&notice.instance_id)?,
        transaction: id(&notice.transaction_id)?,
        minor: id(&notice.minor_units)?,
    };
    if notice.currency != "USD" || !rail.verify_notice(payment, &notice.proof) {
        return Err(ErrorCode::Forbidden);
    }
    ConfirmPayment::capture(&payments, payment).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn rails(integrations: &crate::integrations::Configured) -> Option<&[Rail]> {
    integrations.as_ref().map(|c| c.rails.as_ref())
}

pub fn seal(
    integrations: &crate::integrations::Configured,
    id: core_types::OrderId,
    action: commerce::CheckoutAction,
) -> Option<Vec<u8>> {
    runtime::checkout::seal(&integrations.as_ref()?.upstream, id, action)
}

use super::{dto::ErrorEnvelope, federation::AuthorizationLink};

#[utoipa::path(post,path="/api/v2/orders/{id}/wechat",operation_id="authorizePayment",
    params(("id"=String,Path)),responses((status=200,body=AuthorizationLink),(status="default",body=ErrorEnvelope)))]
pub async fn wechat_start(
    State(integrations): State<crate::integrations::Configured>,
    State(orders): State<storage::PgOrders>,
    State(site_origin): State<String>,
    State(payments): State<storage::PgPayments>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<Response> {
    orders.order(actor.id, id).await?;
    let checkout = payments.checkout(id).await?.ok_or(ErrorCode::NotFound)?;
    let rail = commerce::original(
        rails(&integrations).ok_or(ErrorCode::NotFound)?,
        &checkout.quote,
    )
    .map_err(storage::StorageError::from)?;
    let state = random_value();
    let browser = random_value();
    let url = rail
        .wechat_url(&state)
        .map_err(|_| ErrorCode::Unsatisfied)?;
    payments
        .begin_wechat(
            id,
            &session_digest(&headers)?,
            &digest(state),
            &digest(&browser),
        )
        .await?;
    let secure = if site_origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "payment_flow={browser}; HttpOnly; SameSite=Lax; Path=/api/v2/wechat/payment/callback; Max-Age=300{secure}"
    );
    Ok(([("set-cookie", cookie)], Json(AuthorizationLink { url })).into_response())
}

pub async fn wechat_callback(
    State(integrations): State<crate::integrations::Configured>,
    State(identity): State<storage::PgIdentity>,
    State(orders): State<storage::PgOrders>,
    State(payments): State<storage::PgPayments>,
    headers: HeaderMap,
    Query(query): Query<super::federation::Callback>,
) -> Result<Response> {
    let browser = cookie(&headers, "payment_flow")?.ok_or(ErrorCode::Unauthenticated)?;
    let current = cookie(&headers, "session")?.map(digest);
    let (id, session) = payments
        .take_wechat(&digest(query.state), &digest(browser), current.as_deref())
        .await?;
    let actor = identity.load(&session).await?;
    orders.order(actor.id, id).await?;
    let redirect = axum::response::Redirect::to(&format!("/checkout/{id}"));
    let Some(code) = query
        .code
        .filter(|s| !s.is_empty() && s.len() <= 512 && query.error.is_none())
    else {
        return Ok(redirect.into_response());
    };
    let checkout = payments.checkout(id).await?.ok_or(ErrorCode::NotFound)?;
    let rail = commerce::original(
        rails(&integrations).ok_or(ErrorCode::NotFound)?,
        &checkout.quote,
    )
    .map_err(storage::StorageError::from)?;
    PlaceOrder::prepay(
        &orders,
        rail,
        id.try_into()?,
        &code,
        &session,
        |id, action| seal(&integrations, id, action),
    )
    .await?;
    Ok(redirect.into_response())
}
