use super::ListQuery;
use crate::http::common::*;
use crate::http::dto::*;
use crate::http::payment;
use commerce::{ConfirmPayment, PlaceOrder, ProcessRefund};
use storage::PgAdjustments;

crate::substate! {
    Checkout {
        orders: storage::PgOrders,
        payments: storage::PgPayments,
        integrations: crate::integrations::Configured,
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
    State(checkout): State<Checkout>,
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
    let id = PlaceOrder::execute(
        &checkout.orders,
        op,
        place,
        payment::rails(&checkout.integrations),
        |id, action| payment::seal(&checkout.integrations, id, action),
    )
    .await?
    .get();
    let view = read_order(&checkout, actor.id, id).await?;
    let status = if checkout.integrations.as_ref().is_some()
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
    State(checkout): State<Checkout>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Response> {
    let view = read_order(&checkout, actor.id, id).await?;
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
    State(adjustments): State<storage::PgAdjustments>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<Adjustment>,
) -> Result<(StatusCode, Json<Reference>)> {
    let result = adjust(&adjustments, WriteRequest::console(&actor, &headers), body).await?;
    Ok((StatusCode::CREATED, Json(result)))
}

pub(crate) async fn adjust(
    adjustments: &PgAdjustments,
    write: WriteRequest<'_>,
    body: Adjustment,
) -> Result<Reference> {
    let actor = write.actor;
    let op = write.operation(None, &body)?;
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
    State(refunds): State<storage::PgRefunds>,
    User(actor): User,
    Path(order): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<RefundRequest>,
) -> Result<(StatusCode, Json<Reference>)> {
    if body.amount.scale != 2 || body.amount.currency != "USD" {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = command(&actor, &headers, "refund_request", None, &(order, &body))?;
    let row = ProcessRefund::request(
        &refunds,
        cmd,
        commerce::RefundApplication {
            order: order.try_into()?,
            minor: id(&body.amount.minor_units)?,
            reason: text(body.reason)?,
        },
    )
    .await?
    .get();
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
    State(integrations): State<crate::integrations::Configured>,
    State(refunds): State<storage::PgRefunds>,
    State(tasks): State<tokio_util::task::TaskTracker>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<RefundApproval>,
) -> Result<(StatusCode, Json<Reference>)> {
    actor.require("approve_refund")?;
    let cmd = command(&actor, &headers, "approve_refund", None, &body)?;
    let approval = commerce::Approval {
        order: id(&body.order_id)?.try_into()?,
        request: id(&body.request_id)?.try_into()?,
        reason: text(body.reason)?,
    };
    let row = ProcessRefund::approve(&refunds, cmd, approval, |action| {
        if let Some(c) = integrations.as_ref() {
            let rails = c.rails.clone();
            let refunds = refunds.clone();
            tasks.spawn(async move {
                let _ = ProcessRefund::execute(&refunds, &rails, action).await;
            });
        }
    })
    .await?
    .get();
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
    State(orders): State<storage::PgOrders>,
    Admin(actor): Admin,
    Path(order): Path<i64>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<Reference>)> {
    let cmd = command(&actor, &headers, "fulfill", None, &order)?;
    let result = orders.restore_fulfillment(cmd, order).await?;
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
    State(orders): State<storage::PgOrders>,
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
    let mut rows = orders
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
        items: rows.into_iter().map(|row| order(row, at)).collect(),
        as_of: at.to_rfc3339(),
        next_cursor,
    }))
}

async fn read_order(checkout: &Checkout, owner: i64, id: i64) -> Result<OrderView> {
    let mut view = order(checkout.orders.order(owner, id).await?, chrono::Utc::now());
    if view.next_action.is_some()
        && let Some(c) = checkout.integrations.as_ref()
        && let Some(checkout) = checkout.payments.checkout(id).await?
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

fn order(o: storage::read::Order, observed_at: chrono::DateTime<chrono::Utc>) -> OrderView {
    use commerce::OrderState;
    let state = OrderState::at(o.paid_at, o.cancelled_at, o.expires_at, observed_at);
    OrderView {
        id: o.id.to_string(),
        product_id: o.product,
        status: match state {
            OrderState::Pending => OrderStatus::Pending,
            OrderState::Cancelled => OrderStatus::Cancelled,
            OrderState::Expired => OrderStatus::Expired,
            OrderState::Paid => OrderStatus::Paid,
            OrderState::Late => OrderStatus::Late,
        },
        total: Tender {
            minor_units: o.minor_units.to_string(),
            currency: o.currency,
            scale: 2,
        },
        fulfillment: if state.paid() {
            FulfillmentStatus::Granted
        } else {
            FulfillmentStatus::Pending
        },
        next_action: (state == OrderState::Pending).then_some(CheckoutAction::Pending),
        created_at: o.created_at.to_rfc3339(),
        expires_at: o.expires_at.to_rfc3339(),
        revision: (1 + i32::from(state.paid()) + i32::from(o.cancelled_at.is_some())).to_string(),
    }
}
#[utoipa::path(post,path="/api/v2/orders/{id}/cancel",operation_id="cancelOrder",params(("id"=String,Path)),
 responses((status=200,body=OrderView),(status="default",body=ErrorEnvelope)))]
pub async fn cancel_order(
    State(checkout): State<Checkout>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<OrderView>> {
    checkout.orders.cancel_order(actor.id, id).await?;
    Ok(Json(read_order(&checkout, actor.id, id).await?))
}
#[utoipa::path(post,path="/api/v2/orders/{id}/confirm",operation_id="confirmOrder",params(("id"=String,Path)),
 responses((status=200,body=OrderView),(status="default",body=ErrorEnvelope)))]
pub async fn confirm_order(
    State(checkout): State<Checkout>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<OrderView>> {
    ConfirmPayment::query(
        &checkout.payments,
        payment::rails(&checkout.integrations),
        actor.id.try_into()?,
        id.try_into()?,
    )
    .await?;
    Ok(Json(read_order(&checkout, actor.id, id).await?))
}
#[cfg(feature = "fixtures")]
pub async fn simulate_notice(
    State(simulator): State<Option<std::sync::Arc<payments::simulated::Simulated>>>,
    State(payments): State<storage::PgPayments>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<SimulatedNotice>> {
    let Some(rail) = simulator else {
        return Err(ErrorCode::NotFound);
    };
    let payment = payments.simulate_capture(actor.id, id).await?;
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
pub async fn wallet(
    State(ledger): State<storage::PgLedger>,
    User(actor): User,
) -> Result<Json<WalletView>> {
    let w = ledger.wallet(actor.id.try_into()?).await?;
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
    State(refunds): State<storage::PgRefunds>,
    User(actor): User,
    Path(order): Path<i64>,
) -> Result<Json<Vec<PendingRefund>>> {
    actor.require("read_orders")?;
    actor.require("approve_refund")?;
    Ok(Json(
        refunds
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
