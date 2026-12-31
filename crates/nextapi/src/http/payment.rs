use super::dto::CheckoutAction;
use axum::{body::Bytes, extract::RawQuery, http::Method};
use commerce::{BoundedNotice, ConfirmPayment, NoticeMethod, PayerRail, PlaceOrder};
use payments::Rail;

use super::{common::*, dto::ErrorCode};

#[cfg(feature = "fixtures")]
pub async fn receive(
    State(app): State<Services>,
    Json(notice): Json<super::dto::SimulatedNotice>,
) -> Result<StatusCode> {
    let crate::Deployment::Fixtures { rail, .. } = &app.deployment else {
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
    ConfirmPayment::capture(&app.payments, payment).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn rails(app: &Services) -> Option<&[Rail]> {
    app.integrations().map(|c| c.rails.as_ref())
}

pub fn seal(
    app: &Services,
    id: core_types::OrderId,
    action: commerce::CheckoutAction,
) -> Option<Vec<u8>> {
    let action = match action {
        commerce::CheckoutAction::QrCode(value) => CheckoutAction::QrCode { value },
        commerce::CheckoutAction::Redirect(url) => CheckoutAction::Redirect { url },
        commerce::CheckoutAction::Component { reference } => {
            CheckoutAction::Component { reference }
        }
        commerce::CheckoutAction::Pending => CheckoutAction::Pending,
        commerce::CheckoutAction::WechatBridge(bridge) => CheckoutAction::WechatBridge {
            app_id: bridge.app_id,
            timestamp: bridge.timestamp,
            nonce: bridge.nonce,
            package: bridge.package,
            signature: bridge.signature,
        },
    };
    let context = format!("checkout/{}", id.get());
    app.integrations()?
        .seal(context.as_bytes(), serde_json::to_vec(&action).ok()?)
        .ok()
}

#[derive(serde::Deserialize)]
pub struct Callback {
    method: String,
    revision: Option<u64>,
}

pub async fn notify(
    State(app): State<Services>,
    Path(callback): Path<Callback>,
    http: Method,
    RawQuery(raw): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let config = app.integrations().ok_or(ErrorCode::NotFound)?;
    let method = match http {
        Method::GET => NoticeMethod::Get,
        Method::POST => NoticeMethod::Post,
        _ => return Err(ErrorCode::InvalidInput),
    };
    let n = BoundedNotice {
        method,
        raw_query: raw.unwrap_or_default().into_bytes().into_boxed_slice(),
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.as_bytes().into()))
            .collect(),
        body: body.as_ref().into(),
    };
    let reply = ConfirmPayment::notify(
        &app.payments,
        &config.rails,
        &callback.method,
        callback.revision,
        n,
    )
    .await?;
    Ok((
        StatusCode::from_u16(reply.status).map_err(|_| ErrorCode::Unavailable)?,
        [("content-type", reply.content_type)],
        reply.body.into_vec(),
    )
        .into_response())
}

use super::{dto::ErrorEnvelope, federation::AuthorizationLink};

#[utoipa::path(post,path="/api/v2/orders/{id}/wechat",operation_id="authorizePayment",
    params(("id"=String,Path)),responses((status=200,body=AuthorizationLink),(status="default",body=ErrorEnvelope)))]
pub async fn wechat_start(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<Response> {
    app.orders.order(actor.id, id).await?;
    let checkout = app
        .payments
        .checkout(id)
        .await?
        .ok_or(ErrorCode::NotFound)?;
    let rail = commerce::original(rails(&app).ok_or(ErrorCode::NotFound)?, &checkout.quote)
        .map_err(storage::StorageError::from)?;
    let state = random_value();
    let browser = random_value();
    let url = rail
        .wechat_url(&state)
        .map_err(|_| ErrorCode::Unsatisfied)?;
    app.payments
        .begin_wechat(
            id,
            &session_digest(&headers)?,
            &digest(state),
            &digest(&browser),
        )
        .await?;
    let secure = if app.origin.starts_with("https:") {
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
    State(app): State<Services>,
    headers: HeaderMap,
    Query(query): Query<super::federation::Callback>,
) -> Result<Response> {
    let browser = cookie(&headers, "payment_flow")?.ok_or(ErrorCode::Unauthenticated)?;
    let current = cookie(&headers, "session")?.map(digest);
    let (id, session) = app
        .payments
        .take_wechat(&digest(query.state), &digest(browser), current.as_deref())
        .await?;
    let actor = app.identity.load(&session).await?;
    app.orders.order(actor.id, id).await?;
    let redirect = axum::response::Redirect::to(&format!("/checkout/{id}"));
    let Some(code) = query
        .code
        .filter(|s| !s.is_empty() && s.len() <= 512 && query.error.is_none())
    else {
        return Ok(redirect.into_response());
    };
    let checkout = app
        .payments
        .checkout(id)
        .await?
        .ok_or(ErrorCode::NotFound)?;
    let rail = commerce::original(rails(&app).ok_or(ErrorCode::NotFound)?, &checkout.quote)
        .map_err(storage::StorageError::from)?;
    PlaceOrder::prepay(
        &app.orders,
        rail,
        id.try_into()?,
        &code,
        &session,
        |id, action| seal(&app, id, action),
    )
    .await?;
    Ok(redirect.into_response())
}
