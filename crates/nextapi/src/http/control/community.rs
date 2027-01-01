use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope, Money, Page, Reference},
};
use serde::{Deserialize, Serialize};
use storage::pg::community::{Announcement, Publication};
use utoipa::ToSchema;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Publish {
    title: String,
    body: String,
    expires_at: String,
    group_id: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Bulletin {
    id: String,
    revision: String,
    title: String,
    body: String,
    group_id: Option<String>,
    expires_at: String,
    seen: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    readers: Option<i64>,
}

impl From<Announcement> for Bulletin {
    fn from(n: Announcement) -> Self {
        Self {
            id: n.id.to_string(),
            revision: n.revision.to_string(),
            title: n.title,
            body: n.body,
            group_id: n.group_id.map(|v| v.to_string()),
            expires_at: n.expires_at.to_rfc3339(),
            seen: n.seen,
            readers: n.readers,
        }
    }
}

#[utoipa::path(get,path="/api/v2/announcements",operation_id="announcements",
    responses((status=200,body=Page<Bulletin>),(status="default",body=ErrorEnvelope)))]
pub async fn list(
    State(community): State<storage::PgCommunity>,
    User(actor): User,
) -> Result<Json<Page<Bulletin>>> {
    Ok(page(
        community
            .announcements(actor.id, false)
            .await?
            .into_iter()
            .map(Bulletin::from),
    ))
}

#[utoipa::path(get,path="/api/v2/admin/announcements",operation_id="publishedAnnouncements",
    responses((status=200,body=Page<Bulletin>),(status="default",body=ErrorEnvelope)))]
pub async fn published(
    State(community): State<storage::PgCommunity>,
    Admin(actor): Admin,
) -> Result<Json<Page<Bulletin>>> {
    Ok(page(
        community
            .announcements(actor.id, true)
            .await?
            .into_iter()
            .map(Bulletin::from),
    ))
}

#[utoipa::path(put,path="/api/v2/announcements/{id}/read",operation_id="readAnnouncement",
    params(("id"=String,Path),("If-Match"=String,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn read(
    State(community): State<storage::PgCommunity>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    community
        .mark_read(actor.id, id, revision(&headers)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/v2/admin/announcements",operation_id="publishAnnouncement",request_body=Publish,
    params(("Idempotency-Key"=String,Header)),responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn publish(
    State(announcements): State<storage::PgAnnouncements>,
    actor: Admin,
    headers: HeaderMap,
    Json(body): Json<Publish>,
) -> Result<Json<Reference>> {
    write(&announcements, actor, headers, None, body).await
}

#[utoipa::path(put,path="/api/v2/admin/announcements/{id}",operation_id="editAnnouncement",request_body=Publish,
    params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),
    responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn edit(
    State(announcements): State<storage::PgAnnouncements>,
    actor: Admin,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<Publish>,
) -> Result<Json<Reference>> {
    write(&announcements, actor, headers, Some(id), body).await
}

async fn write(
    announcements: &storage::PgAnnouncements,
    Admin(actor): Admin,
    headers: HeaderMap,
    target: Option<i64>,
    p: Publish,
) -> Result<Json<Reference>> {
    let cmd = command(&actor, &headers, "publish_announcement", target, &p)?;
    let rev = target.map(|_| revision(&headers)).transpose()?;
    if p.body.trim().is_empty() || p.body.len() > 8192 {
        return Err(ErrorCode::InvalidInput);
    }
    let publication = Publication {
        group: p.group_id.as_deref().map(typed_id).transpose()?,
        title: text(p.title)?,
        body: p.body,
        expires: instant(&p.expires_at)?,
        revision: rev,
    };
    let key = announcements.publish(cmd, publication).await?;
    Ok(Json(Reference {
        id: key.to_string(),
        revision: rev.unwrap_or(0).saturating_add(1).to_string(),
    }))
}

#[utoipa::path(delete,path="/api/v2/admin/announcements/{id}",operation_id="withdrawAnnouncement",
    params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn withdraw(
    State(announcements): State<storage::PgAnnouncements>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &headers, "withdraw_announcement", Some(id), &())?;
    announcements.withdraw(cmd, revision(&headers)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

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

#[utoipa::path(post,path="/api/v2/admin/vouchers",operation_id="issueVoucher",request_body=VoucherIssue,
    params(("Idempotency-Key"=String,Header)),responses((status=201,body=Voucher),(status="default",body=ErrorEnvelope)))]
pub async fn issue(
    State(vouchers): State<storage::PgVoucherAdmin>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<VoucherIssue>,
) -> Result<(StatusCode, Json<Voucher>)> {
    let cmd = command(&actor, &headers, "issue_voucher", None, &body)?;
    if body.registration_only && body.beneficiary.is_some() {
        return Err(ErrorCode::InvalidInput);
    }
    if body.group_id.is_some() != body.days.is_some()
        || body.days.is_some_and(|v| !(1..=366).contains(&v))
        || (body.registration_only && (body.concurrency.is_some() || body.days.is_some()))
        || body.concurrency.is_some_and(|v| {
            body.days.is_some() || !(1..=1000).contains(&v) || v.to_string() != body.amount.amount
        })
    {
        return Err(ErrorCode::InvalidInput);
    }
    let delivery = random_value();
    let (key, fresh) = vouchers
        .issue_voucher(
            cmd,
            storage::pg::community::VoucherOffer {
                digest: &digest(&delivery),
                beneficiary: body.beneficiary.as_deref().map(typed_id).transpose()?,
                amount: amount(body.amount)?,
                expires: instant(&body.expires_at)?,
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

#[utoipa::path(delete,path="/api/v2/admin/vouchers/{id}",operation_id="revokeVoucher",
    params(("id"=String,Path),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn revoke(
    State(vouchers): State<storage::PgVoucherAdmin>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &headers, "revoke_voucher", Some(id), &())?;
    vouchers.revoke_voucher(cmd).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/v2/vouchers/redeem",operation_id="redeemVoucher",request_body=Redeem,
    params(("Idempotency-Key"=String,Header)),responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn redeem(
    State(redemptions): State<storage::PgRedemptions>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<Redeem>,
) -> Result<Json<Reference>> {
    if body.code.len() != 64 {
        return Err(ErrorCode::InvalidInput);
    }
    let hash = digest(body.code);
    let cmd = command(&actor, &headers, "redeem_voucher", None, &hash)?;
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

#[utoipa::path(get,path="/api/v2/admin/vouchers",operation_id="listVouchers",
    params(("cursor"=Option<String>,Query)),responses((status=200,body=Page<VoucherRecord>),(status="default",body=ErrorEnvelope)))]
pub async fn vouchers(
    State(community): State<storage::PgCommunity>,
    Admin(_): Admin,
    Query(query): Query<super::ListQuery>,
) -> Result<Json<Page<VoucherRecord>>> {
    records(&community, None, query.cursor).await
}

#[utoipa::path(get,path="/api/v2/me/redemptions",operation_id="myRedemptions",
    params(("cursor"=Option<String>,Query)),responses((status=200,body=Page<VoucherRecord>),(status="default",body=ErrorEnvelope)))]
pub async fn redemptions(
    State(community): State<storage::PgCommunity>,
    User(actor): User,
    Query(query): Query<super::ListQuery>,
) -> Result<Json<Page<VoucherRecord>>> {
    records(&community, Some(actor.id), query.cursor).await
}

/// Export the same redacted projection as the list, one bounded page at a time.
#[utoipa::path(get,path="/api/v2/admin/vouchers/export",operation_id="exportVouchers",
    responses((status=200,content_type="application/x-ndjson",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn export_vouchers(
    State(community): State<storage::PgCommunity>,
    Admin(_): Admin,
) -> Response {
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
    community: &storage::PgCommunity,
    owner: Option<i64>,
    cursor: Option<String>,
) -> Result<Json<Page<VoucherRecord>>> {
    let rows = community
        .vouchers(owner, cursor.as_deref().map(id).transpose()?)
        .await?;
    Ok(cursor_page(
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
        |v| &v.id,
    ))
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

#[utoipa::path(put,path="/api/v2/admin/vouchers/batch",operation_id="editVouchers",request_body=VoucherBatch,
 params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn batch(
    State(vouchers): State<storage::PgVoucherAdmin>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<VoucherBatch>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &h, "edit_vouchers", None, &body)?;
    let (keys, expires) = match body {
        VoucherBatch::Revoke { ids } => (ids, None),
        VoucherBatch::Expire { ids, expires_at } => (ids, Some(instant(&expires_at)?)),
    };
    if !(1..=100).contains(&keys.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    vouchers.edit_vouchers(cmd, ids(&keys)?, expires).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct VoucherCounts {
    total: i64,
    used: i64,
    revoked: i64,
    expired: i64,
}
#[utoipa::path(get,path="/api/v2/admin/vouchers/stats",operation_id="voucherCounts",responses((status=200,body=VoucherCounts),(status="default",body=ErrorEnvelope)))]
pub async fn stats(
    State(community): State<storage::PgCommunity>,
    Admin(_): Admin,
) -> Result<Json<VoucherCounts>> {
    let (total, used, revoked, expired) = community.voucher_counts().await?;
    Ok(Json(VoucherCounts {
        total,
        used,
        revoked,
        expired,
    }))
}
