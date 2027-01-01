use crate::http::{
    control::usage::ListQuery,
    dto::{Reference, Tender, parse_instant},
    error::{Error, ErrorEnvelope},
    page::Page,
    response::tagged,
    session::{Admin, User, digest},
    write::{self, id},
};
use application::checkout::{ManageOrders, Order, Orders};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
};
use commerce::{OrderState, order::NextAction};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::http::payment::PaymentMethod;
type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OrderCreate {
    pub product_id: String,
    pub product_revision: String,
    pub method: PaymentMethod,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CheckoutAction {
    QrCode {
        value: String,
    },
    Redirect {
        url: String,
    },
    Component {
        reference: String,
    },
    WechatAuthorization,
    WechatBridge {
        app_id: String,
        timestamp: String,
        nonce: String,
        package: String,
        signature: String,
    },
    Pending,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrderStatus {
    Pending,
    Cancelled,
    Expired,
    Paid,
    Late,
    Review,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FulfillmentStatus {
    Pending,
    Paused,
    Granted,
    Failed,
    Review,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OrderView {
    pub id: String,
    pub product_id: String,
    pub status: OrderStatus,
    pub total: Tender,
    pub fulfillment: FulfillmentStatus,
    pub next_action: Option<CheckoutAction>,
    pub created_at: String,
    pub expires_at: String,
    pub revision: String,
}

#[utoipa::path(
    post, path = "/api/v2/orders", operation_id = "createOrder", tag = "commerce",
    params(("Idempotency-Key" = String, Header)),
    request_body = OrderCreate,
    responses(
        (status = 201, body = OrderView),
        (status = 202, body = OrderView),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_order<S: Orders>(
    State(checkout): State<S>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<OrderCreate>,
) -> Result<(StatusCode, Json<OrderView>)> {
    let write = write::metadata(&headers, None, &body)?;
    let method = serde_json::to_value(body.method).map_err(|_| Error::InvalidInput)?;
    let method = method.as_str().ok_or(Error::InvalidInput)?;
    let place = commerce::Place {
        buyer: actor.id.try_into()?,
        authority_revision: actor.revision,
        method,
        product_id: &body.product_id,
        product_revision: &body.product_revision,
    };
    let placed = checkout.place(write, place).await?;
    let status = if placed.pending_external_action {
        StatusCode::ACCEPTED
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(view(placed.order))))
}

#[utoipa::path(
    get, path = "/api/v2/orders/{id}", operation_id = "getOrder", tag = "commerce",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = OrderView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_order<S: Orders>(
    State(checkout): State<S>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Response> {
    let view = view(checkout.order(actor.id, id).await?);
    Ok(tagged(&view.revision, &view))
}

#[utoipa::path(
    post, path = "/api/v2/admin/orders/{id}/fulfill", operation_id = "retryFulfillment", tag = "commerce",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header)),
    responses(
        (status = 202, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn retry_fulfillment<S: ManageOrders>(
    State(orders): State<S>,
    Admin(actor): Admin,
    Path(order): Path<i64>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<Reference>)> {
    let meta = write::metadata(&headers, None, &order)?;
    let result = orders.restore_fulfillment(&actor, meta, order).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(Reference {
            id: result.to_string(),
            revision: "1".into(),
        }),
    ))
}

#[utoipa::path(
    get, path = "/api/v2/admin/orders", operation_id = "listAdminOrders", tag = "commerce",
    params(ListQuery),
    responses(
        (status = 200, body = Page<OrderView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_admin_orders<S: ManageOrders>(
    State(orders): State<S>,
    User(actor): User,
    Query(mut q): Query<ListQuery>,
) -> Result<Json<Page<OrderView>>> {
    actor.require("read_orders").map_err(|_| Error::Forbidden)?;
    let limit = q.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) || q.group_id.is_some() || q.model.is_some() {
        return Err(Error::InvalidInput);
    }
    let paid = match q.status.as_deref() {
        None => None,
        Some("paid") => Some(true),
        Some("pending") => Some(false),
        _ => return Err(Error::InvalidInput),
    };
    let cursor = q.cursor.take();
    let scope = hex::encode(digest(
        serde_json::to_vec(&(actor.id, actor.revision, &q)).map_err(|_| Error::InvalidInput)?,
    ));
    let (at, before) = if let Some(cursor) = cursor {
        let mut it = cursor.split('|');
        if it.next() != Some(scope.as_str()) {
            return Err(Error::InvalidInput);
        }
        let at = instant(it.next().ok_or(Error::InvalidInput)?)?;
        let before = id(it.next().ok_or(Error::InvalidInput)?)?;
        if it.next().is_some() {
            return Err(Error::InvalidInput);
        }
        (at, Some(before))
    } else {
        (chrono::Utc::now(), None)
    };
    let rows = orders
        .orders(
            &actor,
            commerce::order::Query {
                before,
                at,
                from: q.from.as_deref().map(instant).transpose()?,
                to: q.to.as_deref().map(instant).transpose()?,
                paid,
                limit: i64::from(limit) + 1,
            },
        )
        .await?;
    let mut page = Page::with_cursor(
        rows.into_iter().map(|summary| {
            let state = summary.state(at);
            let next_action = (state == OrderState::Pending)
                .then_some(NextAction::Checkout(commerce::CheckoutAction::Pending));
            view(Order {
                summary,
                state,
                next_action,
            })
        }),
        limit as usize,
        |row| format!("{scope}|{}|{}", at.to_rfc3339(), row.id),
    );
    page.as_of = at.to_rfc3339();
    Ok(Json(page))
}

#[utoipa::path(post,path="/api/v2/orders/{id}/cancel",operation_id="cancelOrder", tag = "commerce",params(("id"=String,Path)),
 responses((status=200,body=OrderView),(status="default",body=ErrorEnvelope)))]
pub async fn cancel_order<S: Orders>(
    State(checkout): State<S>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<OrderView>> {
    Ok(Json(view(checkout.cancel(actor.id, id).await?)))
}
#[utoipa::path(post,path="/api/v2/orders/{id}/confirm",operation_id="confirmOrder", tag = "commerce",params(("id"=String,Path)),
 responses((status=200,body=OrderView),(status="default",body=ErrorEnvelope)))]
pub async fn confirm_order<S: Orders>(
    State(checkout): State<S>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<OrderView>> {
    Ok(Json(view(
        checkout
            .confirm(actor.id.try_into()?, id.try_into()?)
            .await?,
    )))
}
fn view(
    Order {
        summary: o,
        state,
        next_action,
    }: Order,
) -> OrderView {
    let revision = o.revision().to_string();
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
        next_action: next_action.map(Into::into),
        created_at: o.created_at.to_rfc3339(),
        expires_at: o.expires_at.to_rfc3339(),
        revision,
    }
}

impl From<NextAction> for CheckoutAction {
    fn from(action: NextAction) -> Self {
        use commerce::CheckoutAction as Action;
        let NextAction::Checkout(action) = action else {
            return Self::WechatAuthorization;
        };
        match action {
            Action::QrCode(value) => Self::QrCode { value },
            Action::Redirect(url) => Self::Redirect { url },
            Action::Component { reference } => Self::Component { reference },
            Action::WechatBridge(bridge) => Self::WechatBridge {
                app_id: bridge.app_id,
                timestamp: bridge.timestamp,
                nonce: bridge.nonce,
                package: bridge.package,
                signature: bridge.signature,
            },
            Action::Pending => Self::Pending,
        }
    }
}

fn instant(value: &str) -> Result<chrono::DateTime<chrono::Utc>> {
    parse_instant(value)?;
    value.parse().map_err(|_| Error::InvalidInput)
}

pub fn routes<C: Orders, M: ManageOrders>(checkout: C, order_admin: M) -> Router {
    Router::new()
        .route(
            "/orders",
            post(create_order::<C>).with_state(checkout.clone()),
        )
        .route(
            "/orders/{id}",
            get(get_order::<C>).with_state(checkout.clone()),
        )
        .route(
            "/orders/{id}/cancel",
            post(cancel_order::<C>).with_state(checkout.clone()),
        )
        .route(
            "/orders/{id}/confirm",
            post(confirm_order::<C>).with_state(checkout),
        )
        .route(
            "/admin/orders",
            get(list_admin_orders::<M>).with_state(order_admin.clone()),
        )
        .route(
            "/admin/orders/{id}/fulfill",
            post(retry_fulfillment::<M>).with_state(order_admin),
        )
}
