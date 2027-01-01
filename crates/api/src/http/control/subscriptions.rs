use crate::http::{
    dto::{Money, Reference, usd_amount},
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{Admin, User},
    write::{self, WriteRequest, id, text},
};
use application::subscriptions::{Read, Write};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing,
};
use commerce::subscription::Grant;
use core_types::{GroupId, SubscriptionId, UserId};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SubscriptionWindow {
    pub dimension: String,
    pub from: String,
    pub to: String,
    pub limit: Money,
    pub used: Money,
    pub held: Money,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Subscription {
    pub user_id: String,
    pub revision: String,
    pub revoked: bool,
    pub id: String,
    pub group_id: String,
    pub valid_until: String,
    pub timezone: String,
    pub windows: Vec<SubscriptionWindow>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SubscriptionRequest {
    pub user_id: String,
    pub group_id: String,
    pub days: i32,
    pub timezone: String,
    pub daily: Money,
    pub weekly: Option<Money>,
    pub monthly: Option<Money>,
}

#[utoipa::path(post,path="/api/v2/admin/subscriptions",operation_id="grantSubscription", tag = "subscriptions",
 params(("Idempotency-Key"=String,Header)),request_body=SubscriptionRequest,
 responses((status=201,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn grant_subscription<S: Write>(
    State(subscriptions): State<S>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<SubscriptionRequest>,
) -> Result<(StatusCode, Json<Reference>)> {
    Ok((
        StatusCode::CREATED,
        Json(
            assign_subscription(
                &subscriptions,
                WriteRequest::console(&actor, &headers),
                body,
            )
            .await?,
        ),
    ))
}

pub async fn assign_subscription(
    subscriptions: &impl Write,
    write: WriteRequest<'_>,
    body: SubscriptionRequest,
) -> Result<Reference> {
    let cmd = write.authenticated(None, &body)?;
    let grant = Grant {
        user: typed_id(&body.user_id)?,
        group: typed_id(&body.group_id)?,
        days: body.days,
        timezone: text(body.timezone)?,
        daily: usd_amount(body.daily)?,
        weekly: body.weekly.map(usd_amount).transpose()?,
        monthly: body.monthly.map(usd_amount).transpose()?,
    };
    let (root, revision) = subscriptions.subscribe(cmd, grant).await?;
    Ok(Reference {
        id: root.get().to_string(),
        revision: revision.to_string(),
    })
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
#[serde(deny_unknown_fields)]
pub struct Filters {
    cursor: Option<String>,
    group_id: Option<String>,
    user_id: Option<String>,
}

#[derive(Deserialize)]
pub struct Cursor {
    pub cursor: Option<String>,
}

#[utoipa::path(get,path="/api/v2/subscriptions",operation_id="listSubscriptions", tag = "subscriptions",
 params(("cursor"=Option<String>,Query)), responses((status=200,body=Page<Subscription>),(status="default",body=ErrorEnvelope)))]
pub async fn list<S: Read>(
    State(entitlements): State<S>,
    User(actor): User,
    Query(q): Query<Cursor>,
) -> Result<Json<Page<Subscription>>> {
    Ok(Json(
        read(&entitlements, Some(actor.id.try_into()?), None, q.cursor).await?,
    ))
}

#[utoipa::path(get,path="/api/v2/admin/subscriptions",operation_id="adminSubscriptions", tag = "subscriptions",
 params(Filters), responses((status=200,body=Page<Subscription>),(status="default",body=ErrorEnvelope)))]
pub async fn admin<S: Read>(
    State(entitlements): State<S>,
    Admin(_): Admin,
    Query(q): Query<Filters>,
) -> Result<Json<Page<Subscription>>> {
    Ok(Json(admin_page(&entitlements, q).await?))
}

pub async fn admin_page(entitlements: &impl Read, q: Filters) -> Result<Page<Subscription>> {
    read(
        entitlements,
        q.user_id
            .as_deref()
            .map(id)
            .transpose()?
            .map(UserId::try_from)
            .transpose()?,
        q.group_id
            .as_deref()
            .map(id)
            .transpose()?
            .map(GroupId::try_from)
            .transpose()?,
        q.cursor,
    )
    .await
}

pub async fn read(
    entitlements: &impl Read,
    user: Option<UserId>,
    group: Option<GroupId>,
    cursor: Option<String>,
) -> Result<Page<Subscription>> {
    let windows = entitlements
        .subscriptions(
            user,
            group,
            cursor
                .as_deref()
                .map(id)
                .transpose()?
                .map(SubscriptionId::try_from)
                .transpose()?,
        )
        .await?;
    let mut plans = std::collections::BTreeMap::new();
    for w in windows {
        let plan = plans.entry(w.id.get()).or_insert_with(|| Subscription {
            id: w.id.get().to_string(),
            user_id: w.user_id.get().to_string(),
            revision: w.revision.to_string(),
            revoked: w.revoked,
            group_id: w.group_id.get().to_string(),
            valid_until: w.valid_until.to_rfc3339(),
            timezone: w.timezone,
            windows: Vec::new(),
        });
        plan.windows.push(SubscriptionWindow {
            dimension: w.dimension,
            from: w.starts_at.to_rfc3339(),
            to: w.ends_at.to_rfc3339(),
            limit: money(w.ceiling),
            used: money(w.used),
            held: money(w.held),
        });
    }
    Ok(Page::with_cursor(plans.into_values().rev(), 50, |plan| {
        plan.id.clone()
    }))
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusChange {
    revision: String,
    revoked: bool,
}

#[utoipa::path(put,path="/api/v2/admin/subscriptions/{id}",operation_id="setSubscription", tag = "subscriptions",
 params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=StatusChange,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set<S: Write>(
    State(subscriptions): State<S>,
    Admin(actor): Admin,
    Path(plan): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<StatusChange>,
) -> Result<StatusCode> {
    let cmd = write::authenticated(&actor, &headers, Some(plan), &body)?;
    subscriptions
        .set_subscription(cmd, plan, id(&body.revision)?, body.revoked)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn typed_id<T: TryFrom<i64, Error = core_types::IdError>>(value: &str) -> Result<T> {
    Ok(id(value)?.try_into()?)
}

fn money(amount: String) -> Money {
    Money {
        amount,
        currency: "USD".into(),
    }
}

pub fn routes<R: Read, W: Write>(read: R, write: W) -> Router {
    Router::new()
        .route(
            "/subscriptions",
            routing::get(list::<R>).with_state(read.clone()),
        )
        .route(
            "/admin/subscriptions",
            routing::get(admin::<R>)
                .with_state(read)
                .merge(routing::post(grant_subscription::<W>).with_state(write.clone())),
        )
        .route(
            "/admin/subscriptions/{id}",
            routing::put(set::<W>).with_state(write),
        )
}
