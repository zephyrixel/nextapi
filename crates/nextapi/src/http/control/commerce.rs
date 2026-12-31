use super::ListQuery;
use crate::http::common::*;
use crate::http::dto::*;
use crate::http::payment;
use axum::extract::FromRef;
use commerce::Offers;
use storage::PgAdjustments;

pub struct Adjustments(PgAdjustments);

impl FromRef<Services> for Adjustments {
    fn from_ref(app: &Services) -> Self {
        Self(app.adjustments.clone())
    }
}

#[utoipa::path(
    post, path = "/api/v2/orders", operation_id = "createOrder",
    params(("Idempotency-Key" = String, Header)),
    request_body = OrderCreate,
    responses(
        (status = 201, body = OrderView),
        (status = 202, body = OrderView),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_order(
    State(app): State<Services>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<OrderCreate>,
) -> Result<(StatusCode, Json<OrderView>)> {
    let op = operation(&headers, None, &body)?;
    let method = serde_json::to_value(body.method).map_err(|_| ErrorCode::InvalidInput)?;
    let method = method.as_str().ok_or(ErrorCode::InvalidInput)?;
    let place = commerce::Place {
        buyer: actor.id.try_into()?,
        authority_revision: actor.revision,
        method,
        product_id: &body.product_id,
        product_revision: &body.product_revision,
    };
    let (rails, offers) = if let Some(config) = app.integrations() {
        let (rails, quotes): (Vec<_>, Vec<_>) = config
            .rails
            .iter()
            .filter(|r| {
                r.method == method && r.product.id == body.product_id && r.instance.accepts_new
            })
            .map(|r| (r, (payment::quote(r), r.daily_limit_minor)))
            .unzip();
        (rails, Offers::Published(quotes))
    } else {
        (Vec::new(), Offers::Simulated)
    };
    let id = match app.orders.place(op, place, offers).await? {
        commerce::Placed::Existing(id) => id.get(),
        commerce::Placed::New { order, offer } => {
            if let Some(index) = offer
                && method != "wxpay_jsapi"
            {
                payment::create(&app, actor.id, order.get(), rails[index]).await?;
            }
            order.get()
        }
    };
    let view = read_order(&app, actor.id, id).await?;
    let status = if app.integrations().is_some()
        && matches!(view.next_action, Some(CheckoutAction::Pending))
    {
        StatusCode::ACCEPTED
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(view)))
}

#[utoipa::path(
    get, path = "/api/v2/orders/{id}", operation_id = "getOrder",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = OrderView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_order(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Response> {
    let view = read_order(&app, actor.id, id).await?;
    Ok(tagged(&view.revision, &view))
}

#[utoipa::path(
    post, path = "/api/v2/admin/adjustments", operation_id = "adjustBalance",
    params(("Idempotency-Key" = String, Header)),
    request_body = Adjustment,
    responses(
        (status = 201, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn adjust_balance(
    State(Adjustments(adjustments)): State<Adjustments>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<Adjustment>,
) -> Result<(StatusCode, Json<Reference>)> {
    let result = adjust(&adjustments, &actor, &headers, body).await?;
    Ok((StatusCode::CREATED, Json(result)))
}

pub(crate) async fn adjust(
    adjustments: &PgAdjustments,
    actor: &access::Actor,
    headers: &HeaderMap,
    body: Adjustment,
) -> Result<Reference> {
    let op = operation(headers, None, &body)?;
    let adjustment = ledger::Adjustment {
        actor: actor.id.try_into()?,
        authority_revision: actor.revision,
        owner: id(&body.owner_id)?.try_into()?,
        original: match body.original_id {
            Some(value) => Some(id(&value)?.try_into()?),
            None => None,
        },
        change: amount(body.change)?,
        reason: text(body.reason)?,
    };
    let result = adjustments.adjust(op, adjustment).await?;
    Ok(Reference {
        id: result.get().to_string(),
        revision: "1".into(),
    })
}

#[utoipa::path(
    post, path = "/api/v2/orders/{id}/refund-requests", operation_id = "requestRefund",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header)),
    request_body = RefundRequest,
    responses(
        (status = 201, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn request_refund(
    State(app): State<Services>,
    User(actor): User,
    Path(order): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<RefundRequest>,
) -> Result<(StatusCode, Json<Reference>)> {
    if body.amount.scale != 2 || body.amount.currency != "USD" {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = command(actor.id, &headers, "refund_request", None, &(order, &body))?;
    let row = app
        .store
        .request_refund(
            cmd,
            order,
            id(&body.amount.minor_units)?,
            text(body.reason)?,
        )
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(Reference {
            id: row.to_string(),
            revision: "1".into(),
        }),
    ))
}

#[utoipa::path(
    post, path = "/api/v2/admin/refunds", operation_id = "approveRefund",
    params(("Idempotency-Key" = String, Header)),
    request_body = RefundApproval,
    responses(
        (status = 202, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn approve_refund(
    State(app): State<Services>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<RefundApproval>,
) -> Result<(StatusCode, Json<Reference>)> {
    actor.require("approve_refund")?;
    let cmd = command(actor.id, &headers, "approve_refund", None, &body)?;
    let reason = text(body.reason)?;
    let row = app
        .store
        .approve_refund(
            cmd,
            actor.revision,
            id(&body.order_id)?,
            id(&body.request_id)?,
            reason,
        )
        .await?;
    if app.integrations().is_some() {
        let worker = app.clone();
        app.tasks.spawn(async move {
            let _ = payment::refund(&worker, row).await;
        });
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(Reference {
            id: row.to_string(),
            revision: "1".into(),
        }),
    ))
}

#[utoipa::path(
    post, path = "/api/v2/admin/orders/{id}/fulfill", operation_id = "retryFulfillment",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header)),
    responses(
        (status = 202, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn retry_fulfillment(
    State(app): State<Services>,
    Admin(actor): Admin,
    Path(order): Path<i64>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<Reference>)> {
    let cmd = command(actor.id, &headers, "fulfill", None, &order)?;
    let result = app.store.restore_fulfillment(cmd, order).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(Reference {
            id: result.to_string(),
            revision: "1".into(),
        }),
    ))
}

#[utoipa::path(
    get, path = "/api/v2/admin/orders", operation_id = "listAdminOrders",
    params(ListQuery),
    responses(
        (status = 200, body = Page<OrderView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_admin_orders(
    State(app): State<Services>,
    User(actor): User,
    Query(mut q): Query<ListQuery>,
) -> Result<Json<Page<OrderView>>> {
    actor.require("read_orders")?;
    let limit = q.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) || q.group_id.is_some() || q.model.is_some() {
        return Err(ErrorCode::InvalidInput);
    }
    let paid = match q.status.as_deref() {
        None => None,
        Some("paid") => Some(true),
        Some("pending") => Some(false),
        _ => return Err(ErrorCode::InvalidInput),
    };
    let cursor = q.cursor.take();
    let scope = hex::encode(digest(
        serde_json::to_vec(&(actor.id, actor.revision, &q)).map_err(|_| ErrorCode::InvalidInput)?,
    ));
    let (at, before) = if let Some(cursor) = cursor {
        let mut it = cursor.split('|');
        if it.next() != Some(scope.as_str()) {
            return Err(ErrorCode::InvalidInput);
        }
        let at = instant(it.next().ok_or(ErrorCode::InvalidInput)?)?;
        let before = id(it.next().ok_or(ErrorCode::InvalidInput)?)?;
        if it.next().is_some() {
            return Err(ErrorCode::InvalidInput);
        }
        (at, Some(before))
    } else {
        (chrono::Utc::now(), None)
    };
    let mut rows = app
        .store
        .orders(
            &actor,
            (before, at),
            q.from.as_deref().map(instant).transpose()?,
            q.to.as_deref().map(instant).transpose()?,
            paid,
            i64::from(limit) + 1,
        )
        .await?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let next_cursor = rows
        .last()
        .filter(|_| more)
        .map(|r| format!("{}|{}|{}", scope, at.to_rfc3339(), r.id));
    Ok(Json(Page {
        items: rows.into_iter().map(order).collect(),
        as_of: at.to_rfc3339(),
        next_cursor,
    }))
}

async fn read_order(app: &Services, owner: i64, id: i64) -> Result<OrderView> {
    let mut view = order(app.store.order(owner, id).await?);
    if view.next_action.is_some()
        && let Some(c) = app.integrations()
        && let Some(checkout) = app.store.checkout(id).await?
    {
        if let Some(mut sealed) = checkout.sealed_action {
            let context = format!("checkout/{id}");
            view.next_action = Some(
                serde_json::from_slice(c.open(context.as_bytes(), &mut sealed)?)
                    .map_err(|_| ErrorCode::Unavailable)?,
            );
        } else if checkout.quote.instance_id == 5 && checkout.prepay_dispatched_at.is_none() {
            view.next_action = Some(CheckoutAction::WechatAuthorization);
        }
    }
    Ok(view)
}

fn order(o: storage::read::Order) -> OrderView {
    let paid = o.paid_at.is_some();
    let expired = o.expires_at <= chrono::Utc::now();
    let cancelled = o.cancelled_at.is_some();
    OrderView {
        id: o.id.to_string(),
        product_id: o.product,
        status: if o.paid_at.is_some_and(|t| t >= o.expires_at || cancelled) {
            OrderStatus::Late
        } else if paid {
            OrderStatus::Paid
        } else if cancelled {
            OrderStatus::Cancelled
        } else if expired {
            OrderStatus::Expired
        } else {
            OrderStatus::Pending
        },
        total: Tender {
            minor_units: o.minor_units.to_string(),
            currency: o.currency,
            scale: 2,
        },
        fulfillment: if paid {
            FulfillmentStatus::Granted
        } else {
            FulfillmentStatus::Pending
        },
        next_action: (!paid && !expired && !cancelled).then_some(CheckoutAction::Pending),
        created_at: o.created_at.to_rfc3339(),
        expires_at: o.expires_at.to_rfc3339(),
        revision: (1 + i32::from(paid) + i32::from(cancelled)).to_string(),
    }
}
#[utoipa::path(post,path="/api/v2/orders/{id}/cancel",operation_id="cancelOrder",params(("id"=String,Path)),
 responses((status=200,body=OrderView),(status="default",body=ErrorEnvelope)))]
pub async fn cancel_order(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<OrderView>> {
    app.store.cancel_order(actor.id, id).await?;
    Ok(Json(read_order(&app, actor.id, id).await?))
}
#[utoipa::path(post,path="/api/v2/orders/{id}/confirm",operation_id="confirmOrder",params(("id"=String,Path)),
 responses((status=200,body=OrderView),(status="default",body=ErrorEnvelope)))]
pub async fn confirm_order(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<OrderView>> {
    match &app.deployment {
        crate::Deployment::Integration(_) => payment::reconcile(&app, actor.id, id).await?,
        #[cfg(feature = "fixtures")]
        crate::Deployment::Fixtures { .. } => {
            if let Some(payment) = app.store.capture(actor.id, id).await? {
                app.store.confirm(payment).await?;
            }
        }
    }
    Ok(Json(read_order(&app, actor.id, id).await?))
}
#[cfg(feature = "fixtures")]
pub async fn simulate_notice(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<SimulatedNotice>> {
    let crate::Deployment::Fixtures { rail, .. } = &app.deployment else {
        return Err(ErrorCode::NotFound);
    };
    let payment = app.store.simulate_capture(actor.id, id).await?;
    let proof = rail.issue_notice(payment);
    Ok(Json(SimulatedNotice {
        order_id: id.to_string(),
        instance_id: payment.instance.to_string(),
        transaction_id: payment.transaction.to_string(),
        minor_units: payment.minor.to_string(),
        currency: "USD".into(),
        proof,
    }))
}
#[utoipa::path(get,path="/api/v2/wallet",operation_id="getWallet",responses((status=200,body=WalletView),(status="default",body=ErrorEnvelope)))]
pub async fn wallet(State(app): State<Services>, User(actor): User) -> Result<Json<WalletView>> {
    let w = app.store.wallet(actor.id).await?;
    Ok(Json(WalletView {
        booked: w.booked,
        held: w.held,
        available: w.available,
        currency: "USD".into(),
    }))
}

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct PendingRefund {
    id: String,
    amount: Tender,
    reason: String,
}

#[utoipa::path(get,path="/api/v2/admin/orders/{id}/refunds",operation_id="pendingRefunds",
params(("id"=String,Path)),responses((status=200,body=Vec<PendingRefund>),(status="default",body=ErrorEnvelope)))]
pub async fn pending_refunds(
    State(app): State<Services>,
    User(actor): User,
    Path(order): Path<i64>,
) -> Result<Json<Vec<PendingRefund>>> {
    actor.require("read_orders")?;
    actor.require("approve_refund")?;
    Ok(Json(
        app.store
            .pending_refunds(&actor, order)
            .await?
            .into_iter()
            .map(|(id, minor, reason)| PendingRefund {
                id: id.to_string(),
                amount: Tender {
                    minor_units: minor.to_string(),
                    currency: "USD".into(),
                    scale: 2,
                },
                reason,
            })
            .collect(),
    ))
}
