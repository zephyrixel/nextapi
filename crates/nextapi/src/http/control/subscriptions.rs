use crate::http::{common::*, dto::*};
use core_types::{GroupId, SubscriptionId, UserId};
use serde::{Deserialize, Serialize};
use storage::pg::entitlements::SubscriptionGrant;
use utoipa::{IntoParams, ToSchema};

#[utoipa::path(post,path="/api/v2/admin/subscriptions",operation_id="grantSubscription",
 params(("Idempotency-Key"=String,Header)),request_body=SubscriptionRequest,
 responses((status=201,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn grant_subscription(
    State(subscriptions): State<storage::PgSubscriptions>,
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

pub(crate) async fn assign_subscription(
    subscriptions: &storage::PgSubscriptions,
    write: WriteRequest<'_>,
    body: SubscriptionRequest,
) -> Result<Reference> {
    let cmd = write.command("subscribe", None, &body)?;
    let grant = SubscriptionGrant {
        user: typed_id(&body.user_id)?,
        group: typed_id(&body.group_id)?,
        days: body.days,
        timezone: text(body.timezone)?,
        daily: amount(body.daily)?,
        weekly: body.weekly.map(amount).transpose()?,
        monthly: body.monthly.map(amount).transpose()?,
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
    pub(crate) cursor: Option<String>,
}

#[utoipa::path(get,path="/api/v2/subscriptions",operation_id="listSubscriptions",
 params(("cursor"=Option<String>,Query)), responses((status=200,body=Page<Subscription>),(status="default",body=ErrorEnvelope)))]
pub async fn list(
    State(entitlements): State<storage::PgEntitlements>,
    User(actor): User,
    Query(q): Query<Cursor>,
) -> Result<Json<Page<Subscription>>> {
    Ok(Json(
        read(&entitlements, Some(actor.id.try_into()?), None, q.cursor).await?,
    ))
}

#[utoipa::path(get,path="/api/v2/admin/subscriptions",operation_id="adminSubscriptions",
 params(Filters), responses((status=200,body=Page<Subscription>),(status="default",body=ErrorEnvelope)))]
pub async fn admin(
    State(entitlements): State<storage::PgEntitlements>,
    Admin(_): Admin,
    Query(q): Query<Filters>,
) -> Result<Json<Page<Subscription>>> {
    Ok(Json(admin_page(&entitlements, q).await?))
}

pub(crate) async fn admin_page(
    entitlements: &storage::PgEntitlements,
    q: Filters,
) -> Result<Page<Subscription>> {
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

pub(crate) async fn read(
    entitlements: &storage::PgEntitlements,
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
    let more = plans.len() > 50;
    let mut result: Page<_> = plans.into_values().rev().take(50).collect();
    if more {
        result.next_cursor = result.items.last().map(|p| p.id.clone());
    }
    Ok(result)
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusChange {
    revision: String,
    revoked: bool,
}

#[utoipa::path(put,path="/api/v2/admin/subscriptions/{id}",operation_id="setSubscription",
 params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=StatusChange,
 responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set(
    State(subscriptions): State<storage::PgSubscriptions>,
    Admin(actor): Admin,
    Path(plan): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<StatusChange>,
) -> Result<StatusCode> {
    let action = if body.revoked {
        "revoke_subscription"
    } else {
        "restore_subscription"
    };
    let cmd = command(&actor, &headers, action, Some(plan), &body)?;
    subscriptions
        .set_subscription(cmd, id(&body.revision)?, body.revoked)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
