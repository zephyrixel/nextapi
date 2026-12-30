use super::dto::CheckoutAction;
use axum::{body::Bytes, extract::RawQuery, http::Method};
use commerce::{
    BoundedNotice, NoticeEvidence, NoticeMethod, NoticeOutcome, PaymentRail, VerifiedFact,
};
use payments::Rail;
use storage::pg::payments::Quote;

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
    app.store.confirm(payment).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn quote(rail: &Rail) -> Quote {
    let i = &rail.instance;
    Quote {
        product_id: rail.product.id.clone(),
        product_revision: rail.product_revision.clone(),
        title: rail.product.title.clone(),
        principal_minor: rail.product.principal_minor,
        bonus_minor: rail.product.bonus_minor,
        rate_ppm: rail.product.rate_ppm,
        fee_bps: rail.product.fee_bps,
        timeout_minutes: rail.product.timeout_minutes,
        instance_id: i.id.0 as i64,
        merchant: i.merchant.clone(),
        revision: i.revision as i64,
        currency: rail.price.currency.code().into(),
        minor: rail.price.minor_units as i64,
    }
}

fn original<'a>(app: &'a Services, q: &Quote) -> Result<&'a Rail> {
    app.integrations()
        .and_then(|i| {
            i.rails.iter().find(|r| {
                let mut frozen = quote(r);
                if let Some((_, base)) = q.product_revision.split_once(':')
                    && base == frozen.product_revision
                {
                    frozen.product_revision.clone_from(&q.product_revision);
                    frozen.title.clone_from(&q.title);
                    frozen.bonus_minor = q.bonus_minor;
                }
                frozen == *q
            })
        })
        .ok_or(ErrorCode::Unsatisfied)
}

pub async fn create(app: &Services, owner: i64, id: i64, rail: &Rail) -> Result<()> {
    let config = app.integrations().ok_or(ErrorCode::Unavailable)?;
    let row = app.store.order(owner, id).await?;
    let request = commerce::ChargeRequest {
        order: id.try_into().map_err(|_| ErrorCode::InvalidInput)?,
        amount: rail.price.clone(),
        expires_at: core_types::InstantUtc::from_micros(row.expires_at.timestamp_micros())
            .map_err(|_| ErrorCode::InvalidInput)?,
    };
    // Once the intent is durable, never resend an ambiguous create on replay.
    let Ok(checkout) = rail.create(&rail.instance, request).await else {
        return Ok(());
    };
    let action = match checkout.action {
        commerce::CheckoutAction::QrCode(value) => CheckoutAction::QrCode { value },
        commerce::CheckoutAction::Redirect(url) => CheckoutAction::Redirect { url },
        commerce::CheckoutAction::Component { reference } => {
            CheckoutAction::Component { reference }
        }
        commerce::CheckoutAction::Pending => CheckoutAction::Pending,
    };
    save_action(app, config, id, checkout.remote.as_deref(), action).await
}

async fn save_action(
    app: &Services,
    config: &crate::integrations::Integrations,
    id: i64,
    remote: Option<&str>,
    action: CheckoutAction,
) -> Result<()> {
    let context = format!("checkout/{id}");
    let sealed = config.seal(
        context.as_bytes(),
        serde_json::to_vec(&action).map_err(|_| ErrorCode::Unavailable)?,
    )?;
    app.store.save_checkout(id, remote, &sealed).await?;
    Ok(())
}

pub async fn reconcile(app: &Services, owner: i64, id: i64) -> Result<()> {
    let row = app.store.order(owner, id).await?;
    if row.paid_at.is_some() {
        return Ok(());
    }
    let c = app.store.checkout(id).await?.ok_or(ErrorCode::NotFound)?;
    let rail = original(app, &c.quote)?;
    let reference = rail.reference(
        id.try_into().map_err(|_| ErrorCode::InvalidInput)?,
        c.remote,
    );
    if let VerifiedFact::Paid(r) = rail
        .query(&rail.instance, reference)
        .await
        .map_err(|_| ErrorCode::Unavailable)?
    {
        app.store.confirm_external(r, c.quote.revision).await?;
    }
    Ok(())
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
    let mut candidates = config.rails.iter().filter(|r| {
        r.method == callback.method
            && callback
                .revision
                .is_none_or(|rev| rev == r.instance.revision)
    });
    let rail = candidates.next().ok_or(ErrorCode::NotFound)?;
    // A legacy URL identifies a rail only if the method has one revision.
    if candidates.next().is_some() {
        return Err(ErrorCode::Conflict);
    }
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
    let outcome = match rail.verify(&rail.instance, n).await {
        Ok(NoticeEvidence::Verified(VerifiedFact::Paid(receipt))) => {
            match app
                .store
                .confirm_external(receipt, rail.instance.revision as i64)
                .await
            {
                Ok(()) => NoticeOutcome::Persisted,
                Err(
                    storage::StorageError::Conflict
                    | storage::StorageError::Missing
                    | storage::StorageError::Invalid,
                ) => NoticeOutcome::Rejected,
                Err(_) => NoticeOutcome::Retry,
            }
        }
        Err(commerce::VerifyError::Unavailable) => NoticeOutcome::Retry,
        _ => NoticeOutcome::Rejected,
    };
    let reply = rail.acknowledge(outcome);
    Ok((
        StatusCode::from_u16(reply.status).map_err(|_| ErrorCode::Unavailable)?,
        [("content-type", reply.content_type)],
        reply.body.into_vec(),
    )
        .into_response())
}

pub async fn refund(app: &Services, action: i64) -> Result<()> {
    let Some(job) = app.store.claim_refund(action).await? else {
        return Ok(());
    };
    let rail = original(app, &job.checkout.quote)?;
    let charge = rail.reference(
        job.order.try_into().map_err(|_| ErrorCode::InvalidInput)?,
        job.checkout.remote,
    );
    let original = commerce::Receipt {
        charge,
        transaction: job.checkout.transaction_ref.ok_or(ErrorCode::Unsatisfied)?,
        amount: rail.price.clone(),
        source: commerce::ConfirmationSource::Query,
        confirmed_at: core_types::InstantUtc::from_micros(chrono::Utc::now().timestamp_micros())
            .map_err(|_| ErrorCode::InvalidInput)?,
    };
    let reference = commerce::RefundRef {
        original,
        id: action.try_into().map_err(|_| ErrorCode::InvalidInput)?,
    };
    let amount = commerce::Tender {
        minor_units: job.amount.into(),
        ..rail.price.clone()
    };
    let result = if job.send {
        rail.refund(
            &rail.instance,
            commerce::RefundRequest {
                action: reference,
                amount: amount.clone(),
            },
        )
        .await
    } else {
        rail.query_refund(&rail.instance, reference).await
    };
    match result {
        Ok(commerce::RefundFact::Completed(_, actual)) if amount == actual => {
            app.store.record_refund(action, true).await?
        }
        Ok(commerce::RefundFact::Failed(_)) => app.store.record_refund(action, false).await?,
        _ => {} // Keep the hold. Neither timeout nor mismatched evidence proves a failure.
    }
    Ok(())
}

pub async fn maintain(app: Services) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(45));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {_=app.shutdown.cancelled()=>return,_=tick.tick()=>{}}
        if let Ok(ids) = app.store.pending_external_refunds().await {
            for action in ids {
                if app.shutdown.is_cancelled() {
                    return;
                }
                let _ = refund(&app, action).await;
            }
        }
    }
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
    app.store.order(actor.id, id).await?;
    let checkout = app.store.checkout(id).await?.ok_or(ErrorCode::NotFound)?;
    let rail = original(&app, &checkout.quote)?;
    let state = random_value();
    let browser = random_value();
    let url = rail
        .wechat_url(&state)
        .map_err(|_| ErrorCode::Unsatisfied)?;
    app.store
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
        .store
        .take_wechat(&digest(query.state), &digest(browser), current.as_deref())
        .await?;
    let actor = app.store.session(&session).await?;
    app.store.order(actor.id, id).await?;
    let redirect = axum::response::Redirect::to(&format!("/checkout/{id}"));
    let Some(code) = query
        .code
        .filter(|s| !s.is_empty() && s.len() <= 512 && query.error.is_none())
    else {
        return Ok(redirect.into_response());
    };
    let config = app.integrations().ok_or(ErrorCode::NotFound)?;
    let checkout = app.store.checkout(id).await?.ok_or(ErrorCode::NotFound)?;
    let rail = original(&app, &checkout.quote)?;
    let Ok(payer) = rail.wechat_payer(&code).await else {
        return Ok(redirect.into_response());
    };
    let expiry = app.store.dispatch_wechat(id, &session).await?;
    let request = commerce::ChargeRequest {
        order: id.try_into().map_err(|_| ErrorCode::InvalidInput)?,
        amount: rail.price.clone(),
        expires_at: core_types::InstantUtc::from_micros(expiry.timestamp_micros())
            .map_err(|_| ErrorCode::InvalidInput)?,
    };
    if let Ok(bridge) = rail.wechat_prepay(request, payer).await {
        save_action(
            &app,
            config,
            id,
            None,
            CheckoutAction::WechatBridge {
                app_id: bridge.app_id,
                timestamp: bridge.timestamp,
                nonce: bridge.nonce,
                package: bridge.package,
                signature: bridge.signature,
            },
        )
        .await?;
    }
    Ok(redirect.into_response())
}
