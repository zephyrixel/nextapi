use super::ListQuery;
use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope, Money, Page},
};
use serde::{Deserialize, Serialize};
use storage::pg::promotions::{Campaign, Offer};
use utoipa::ToSchema;

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PromotionInput {
    label: String,
    domain: Option<String>,
    reward: Money,
    starts_at: String,
    ends_at: String,
    use_limit: i32,
}
impl PromotionInput {
    fn validate(self) -> Result<Offer> {
        let domain = self.domain.map(|d| d.to_ascii_lowercase());
        let start = instant(&self.starts_at)?;
        let end = instant(&self.ends_at)?;
        let reward = amount(self.reward)?;
        if domain
            .as_deref()
            .is_some_and(|d| !access::registration::domain_ok(d))
            || self.label.chars().any(char::is_control)
            || !commerce::promotion::valid_terms(start, end, self.use_limit, &reward)
        {
            return Err(ErrorCode::InvalidInput);
        }
        Ok(Offer {
            label: text(self.label.trim().into())?,
            domain,
            reward,
            starts_at: start,
            ends_at: end,
            use_limit: self.use_limit,
        })
    }
}

#[derive(Serialize, ToSchema)]
pub struct Promotion {
    id: String,
    revision: String,
    label: String,
    domain: Option<String>,
    reward: String,
    starts_at: String,
    ends_at: String,
    use_limit: i32,
    used: i32,
    state: String,
}

impl From<Campaign> for Promotion {
    fn from(c: Campaign) -> Self {
        Self {
            id: c.id.to_string(),
            revision: c.revision.to_string(),
            label: c.label,
            domain: c.domain,
            reward: c.reward,
            starts_at: c.starts_at.to_rfc3339(),
            ends_at: c.ends_at.to_rfc3339(),
            use_limit: c.use_limit,
            used: c.used,
            state: c.state,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct PromotionUse {
    id: String,
    user_id: String,
    revision: String,
    settlement_id: String,
    reward: String,
    used_at: String,
}

#[utoipa::path(get,path="/api/v2/admin/promotions",operation_id="listPromotions",params(("cursor"=Option<String>,Query)),
    responses((status=200,body=Page<Promotion>),(status="default",body=ErrorEnvelope)))]
pub async fn list(
    State(promotions): State<storage::PgPromotions>,
    Admin(_): Admin,
    Query(q): Query<ListQuery>,
) -> Result<Json<Page<Promotion>>> {
    let rows = promotions
        .promotions(None, q.cursor.as_deref().map(id).transpose()?)
        .await?;
    Ok(cursor_page(rows.into_iter().map(Promotion::from), |p| {
        &p.id
    }))
}

#[utoipa::path(get,path="/api/v2/admin/promotions/{id}",operation_id="getPromotion",params(("id"=String,Path)),
    responses((status=200,body=Promotion),(status="default",body=ErrorEnvelope)))]
pub async fn get(
    State(promotions): State<storage::PgPromotions>,
    Admin(_): Admin,
    Path(key): Path<i64>,
) -> Result<Json<Promotion>> {
    Ok(Json(
        promotions
            .promotions(Some(key), None)
            .await?
            .pop()
            .ok_or(ErrorCode::NotFound)?
            .into(),
    ))
}

#[utoipa::path(get,path="/api/v2/admin/promotions/{id}/uses",operation_id="promotionUses",
    params(("id"=String,Path),("cursor"=Option<String>,Query)),
    responses((status=200,body=Page<PromotionUse>),(status="default",body=ErrorEnvelope)))]
pub async fn uses(
    State(promotions): State<storage::PgPromotions>,
    Admin(_): Admin,
    Path(key): Path<i64>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Page<PromotionUse>>> {
    let rows = promotions
        .awards(key, q.cursor.as_deref().map(id).transpose()?)
        .await?;
    Ok(cursor_page(
        rows.into_iter().map(|a| PromotionUse {
            id: a.id.to_string(),
            user_id: a.user_id.to_string(),
            revision: a.revision.to_string(),
            settlement_id: a.settlement_id.to_string(),
            reward: a.reward,
            used_at: a.used_at.to_rfc3339(),
        }),
        |p| &p.id,
    ))
}

#[utoipa::path(post,path="/api/v2/admin/promotions",operation_id="createPromotion",request_body=PromotionInput,
    params(("Idempotency-Key"=String,Header)),responses((status=201,body=super::community::Voucher),(status="default",body=ErrorEnvelope)))]
pub async fn create(
    State(promotions): State<storage::PgPromotions>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(input): Json<PromotionInput>,
) -> Result<(StatusCode, Json<super::community::Voucher>)> {
    let cmd = command(&actor, &h, "create_promotion", None, &input)?;
    let code = random_value();
    let (key, fresh) = promotions
        .save_promotion(cmd, input.validate()?, None, &digest(&code))
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(super::community::Voucher {
            id: key.to_string(),
            delivery: fresh.then_some(code),
        }),
    ))
}

#[utoipa::path(put,path="/api/v2/admin/promotions/{id}",operation_id="editPromotion",request_body=PromotionInput,
    params(("id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn edit(
    State(promotions): State<storage::PgPromotions>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
    Json(input): Json<PromotionInput>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &h, "edit_promotion", Some(key), &input)?;
    promotions
        .save_promotion(cmd, input.validate()?, Some(revision(&h)?), &[])
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/v2/admin/promotions/{id}",operation_id="retirePromotion",
    params(("id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn retire(
    State(promotions): State<storage::PgPromotions>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &h, "retire_promotion", Some(key), &())?;
    promotions.retire_promotion(cmd, revision(&h)?).await?;
    Ok(StatusCode::NO_CONTENT)
}
