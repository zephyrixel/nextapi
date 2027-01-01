use crate::http::{
    control::usage::ListQuery,
    dto::{Money, Reference, datetime, usd_amount},
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{Admin, User, digest, random_value},
    write::{authenticated, id, typed_id},
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get as route_get, post, put},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

use application::vouchers::{List, Manage, Redeem as RedeemVoucher};
use commerce::voucher::{VoucherOffer, valid_issue};

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VoucherIssue {
    concurrency: Option<i32>,
    group_id: Option<String>,
    days: Option<i32>,
    #[serde(default)]
    registration_only: bool,
    amount: Money,
    beneficiary: Option<String>,
    expires_at: String,
}

#[derive(Serialize, ToSchema)]
pub struct Voucher {
    pub(super) id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) delivery: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Redeem {
    code: String,
}

#[utoipa::path(post,path="/api/v2/admin/vouchers",tag="community",operation_id="issueVoucher",request_body=VoucherIssue,
    params(("Idempotency-Key"=String,Header)),responses((status=201,body=Voucher),(status="default",body=ErrorEnvelope)))]
pub async fn issue<S: Manage>(
    State(vouchers): State<S>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<VoucherIssue>,
) -> Result<(StatusCode, Json<Voucher>)> {
    let cmd = authenticated(&actor, &headers, None, &body)?;
    if !valid_issue(
        body.registration_only,
        body.beneficiary.is_some(),
        body.group_id.is_some(),
        body.days,
        body.concurrency,
    ) || body
        .concurrency
        .is_some_and(|count| count.to_string() != body.amount.amount)
    {
        return Err(Error::InvalidInput);
    }
    let delivery = random_value();
    let (key, fresh) = vouchers
        .issue_voucher(
            cmd,
            VoucherOffer {
                digest: &digest(&delivery),
                beneficiary: body.beneficiary.as_deref().map(typed_id).transpose()?,
                amount: usd_amount(body.amount)?,
                expires: datetime(&body.expires_at)?,
                registration_only: body.registration_only,
                concurrency: body.concurrency,
                group_id: body.group_id.as_deref().map(typed_id).transpose()?,
                days: body.days,
            },
        )
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(Voucher {
            id: key.to_string(),
            delivery: fresh.then_some(delivery),
        }),
    ))
}

#[utoipa::path(delete,path="/api/v2/admin/vouchers/{id}",tag="community",operation_id="revokeVoucher",
    params(("id"=String,Path),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn revoke<S: Manage>(
    State(vouchers): State<S>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &headers, Some(id), &())?;
    vouchers.revoke_voucher(cmd, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/v2/vouchers/redeem",tag="community",operation_id="redeemVoucher",request_body=Redeem,
    params(("Idempotency-Key"=String,Header)),responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn redeem<S: RedeemVoucher>(
    State(redemptions): State<S>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<Redeem>,
) -> Result<Json<Reference>> {
    if body.code.len() != 64 {
        return Err(Error::InvalidInput);
    }
    let hash = digest(body.code);
    let cmd = authenticated(&actor, &headers, None, &hash)?;
    let key = redemptions.redeem(cmd, &hash).await?;
    Ok(Json(Reference {
        id: key.to_string(),
        revision: "1".into(),
    }))
}

#[derive(Serialize, ToSchema)]
pub struct VoucherRecord {
    concurrency: Option<i32>,
    group_id: Option<String>,
    days: Option<i32>,
    registration_only: bool,
    id: String,
    amount: String,
    beneficiary: Option<String>,
    redeemed_by: Option<String>,
    redeemed_at: Option<String>,
    expires_at: String,
    state: String,
}

#[utoipa::path(get,path="/api/v2/admin/vouchers",tag="community",operation_id="listVouchers",
    params(("cursor"=Option<String>,Query)),responses((status=200,body=Page<VoucherRecord>),(status="default",body=ErrorEnvelope)))]
pub async fn vouchers<S: List>(
    State(community): State<S>,
    Admin(_): Admin,
    Query(query): Query<ListQuery>,
) -> Result<Json<Page<VoucherRecord>>> {
    records(&community, None, query.cursor).await
}

#[utoipa::path(get,path="/api/v2/me/redemptions",tag="community",operation_id="myRedemptions",
    params(("cursor"=Option<String>,Query)),responses((status=200,body=Page<VoucherRecord>),(status="default",body=ErrorEnvelope)))]
pub async fn redemptions<S: List>(
    State(community): State<S>,
    User(actor): User,
    Query(query): Query<ListQuery>,
) -> Result<Json<Page<VoucherRecord>>> {
    records(&community, Some(actor.id), query.cursor).await
}

/// Export the same redacted projection as the list, one bounded page at a time.
#[utoipa::path(get,path="/api/v2/admin/vouchers/export",tag="community",operation_id="exportVouchers",
    responses((status=200,content_type="application/x-ndjson",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn export_vouchers<S: List>(State(community): State<S>, Admin(_): Admin) -> Response {
    use axum::body::Body;
    let stream = futures_util::stream::try_unfold(Some((community, None)), |page| async move {
        let Some((community, cursor)) = page else {
            return Ok::<_, std::io::Error>(None);
        };
        let Json(page) = records(&community, None, cursor)
            .await
            .map_err(|_| std::io::Error::other("voucher export failed"))?;
        let mut bytes = Vec::new();
        for row in page.items {
            serde_json::to_writer(&mut bytes, &row)?;
            bytes.push(b'\n');
        }
        Ok(Some((
            bytes,
            page.next_cursor.map(|next| (community, Some(next))),
        )))
    });
    (
        [
            ("content-type", "application/x-ndjson"),
            (
                "content-disposition",
                "attachment; filename=redemptions.ndjson",
            ),
            ("cache-control", "no-store"),
        ],
        Body::from_stream(stream),
    )
        .into_response()
}

async fn records(
    community: &impl List,
    owner: Option<i64>,
    cursor: Option<String>,
) -> Result<Json<Page<VoucherRecord>>> {
    let rows = community
        .vouchers(owner, cursor.as_deref().map(id).transpose()?)
        .await?;
    Ok(Json(Page::with_cursor(
        rows.into_iter().map(|v| VoucherRecord {
            registration_only: v.registration_only,
            concurrency: v.concurrency,
            group_id: v.group_id.map(|g| g.to_string()),
            days: v.days,
            id: v.id.to_string(),
            amount: v.value,
            state: v.state,
            beneficiary: v.beneficiary.map(|owner| owner.to_string()),
            redeemed_by: v.redeemed_by.map(|owner| owner.to_string()),
            redeemed_at: v.redeemed_at.map(|at| at.to_rfc3339()),
            expires_at: v.expires_at.to_rfc3339(),
        }),
        50,
        |v| v.id.clone(),
    )))
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum VoucherBatch {
    Revoke {
        ids: Vec<String>,
    },
    Expire {
        ids: Vec<String>,
        expires_at: String,
    },
}

#[utoipa::path(put,path="/api/v2/admin/vouchers/batch",tag="community",operation_id="editVouchers",request_body=VoucherBatch,
 params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn batch<S: Manage>(
    State(vouchers): State<S>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<VoucherBatch>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &h, None, &body)?;
    let (keys, expires) = match body {
        VoucherBatch::Revoke { ids } => (ids, None),
        VoucherBatch::Expire { ids, expires_at } => (ids, Some(datetime(&expires_at)?)),
    };
    if !(1..=100).contains(&keys.len()) {
        return Err(Error::InvalidInput);
    }
    vouchers
        .edit_vouchers(
            cmd,
            keys.iter().map(|key| id(key)).collect::<Result<Vec<_>>>()?,
            expires,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct VoucherCounts {
    total: i64,
    used: i64,
    revoked: i64,
    expired: i64,
}
#[utoipa::path(get,path="/api/v2/admin/vouchers/stats",tag="community",operation_id="voucherCounts",responses((status=200,body=VoucherCounts),(status="default",body=ErrorEnvelope)))]
pub async fn stats<S: List>(
    State(community): State<S>,
    Admin(_): Admin,
) -> Result<Json<VoucherCounts>> {
    let counts = community.voucher_counts().await?;
    Ok(Json(VoucherCounts {
        total: counts.total,
        used: counts.used,
        revoked: counts.revoked,
        expired: counts.expired,
    }))
}

pub fn routes<L: List, M: Manage, R: RedeemVoucher>(list: L, manage: M, redeem_port: R) -> Router {
    Router::new()
        .route(
            "/admin/vouchers",
            route_get(vouchers::<L>)
                .with_state(list.clone())
                .merge(post(issue::<M>).with_state(manage.clone())),
        )
        .route(
            "/me/redemptions",
            route_get(redemptions::<L>).with_state(list.clone()),
        )
        .route(
            "/admin/vouchers/export",
            route_get(export_vouchers::<L>).with_state(list.clone()),
        )
        .route(
            "/admin/vouchers/stats",
            route_get(stats::<L>).with_state(list),
        )
        .route(
            "/admin/vouchers/batch",
            put(batch::<M>).with_state(manage.clone()),
        )
        .route(
            "/admin/vouchers/{id}",
            delete(revoke::<M>).with_state(manage),
        )
        .route(
            "/vouchers/redeem",
            post(redeem::<R>).with_state(redeem_port),
        )
}
