use crate::http::{
    control::usage::ListQuery,
    dto::{Money, datetime, usd_amount},
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{Admin, digest, random_value},
    write::{authenticated, id, revision, text},
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::get as route_get,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

use super::vouchers::Voucher;
use application::promotions::Promotions;
use commerce::promotion::{Campaign, Offer};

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
        let start = datetime(&self.starts_at)?;
        let end = datetime(&self.ends_at)?;
        let reward = usd_amount(self.reward)?;
        if domain
            .as_deref()
            .is_some_and(|d| !access::registration::domain_ok(d))
            || self.label.chars().any(char::is_control)
            || !commerce::promotion::valid_terms(start, end, self.use_limit, &reward)
        {
            return Err(Error::InvalidInput);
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
            state: c.state.label().into(),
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

#[utoipa::path(get,path="/api/v2/admin/promotions",tag="promotions",operation_id="listPromotions",params(("cursor"=Option<String>,Query)),
    responses((status=200,body=Page<Promotion>),(status="default",body=ErrorEnvelope)))]
pub async fn list<S: Promotions>(
    State(promotions): State<S>,
    Admin(_): Admin,
    Query(q): Query<ListQuery>,
) -> Result<Json<Page<Promotion>>> {
    let rows = promotions
        .promotions(None, q.cursor.as_deref().map(id).transpose()?)
        .await?;
    Ok(Json(Page::with_cursor(
        rows.into_iter().map(Promotion::from),
        50,
        |p| p.id.clone(),
    )))
}

#[utoipa::path(get,path="/api/v2/admin/promotions/{id}",tag="promotions",operation_id="getPromotion",params(("id"=String,Path)),
    responses((status=200,body=Promotion),(status="default",body=ErrorEnvelope)))]
pub async fn get<S: Promotions>(
    State(promotions): State<S>,
    Admin(_): Admin,
    Path(key): Path<i64>,
) -> Result<Json<Promotion>> {
    Ok(Json(
        promotions
            .promotions(Some(key), None)
            .await?
            .pop()
            .ok_or(Error::NotFound)?
            .into(),
    ))
}

#[utoipa::path(get,path="/api/v2/admin/promotions/{id}/uses",tag="promotions",operation_id="promotionUses",
    params(("id"=String,Path),("cursor"=Option<String>,Query)),
    responses((status=200,body=Page<PromotionUse>),(status="default",body=ErrorEnvelope)))]
pub async fn uses<S: Promotions>(
    State(promotions): State<S>,
    Admin(_): Admin,
    Path(key): Path<i64>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Page<PromotionUse>>> {
    let rows = promotions
        .awards(key, q.cursor.as_deref().map(id).transpose()?)
        .await?;
    Ok(Json(Page::with_cursor(
        rows.into_iter().map(|a| PromotionUse {
            id: a.id.to_string(),
            user_id: a.user_id.to_string(),
            revision: a.revision.to_string(),
            settlement_id: a.settlement_id.to_string(),
            reward: a.reward,
            used_at: a.used_at.to_rfc3339(),
        }),
        50,
        |p| p.id.clone(),
    )))
}

#[utoipa::path(post,path="/api/v2/admin/promotions",tag="promotions",operation_id="createPromotion",request_body=PromotionInput,
    params(("Idempotency-Key"=String,Header)),responses((status=201,body=Voucher),(status="default",body=ErrorEnvelope)))]
pub async fn create<S: Promotions>(
    State(promotions): State<S>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(input): Json<PromotionInput>,
) -> Result<(StatusCode, Json<Voucher>)> {
    let cmd = authenticated(&actor, &h, None, &input)?;
    let code = random_value();
    let (key, fresh) = promotions
        .save_promotion(cmd, input.validate()?, None, &digest(&code))
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(Voucher {
            id: key.to_string(),
            delivery: fresh.then_some(code),
        }),
    ))
}

#[utoipa::path(put,path="/api/v2/admin/promotions/{id}",tag="promotions",operation_id="editPromotion",request_body=PromotionInput,
    params(("id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn edit<S: Promotions>(
    State(promotions): State<S>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
    Json(input): Json<PromotionInput>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &h, Some(key), &input)?;
    promotions
        .save_promotion(cmd, input.validate()?, Some((key, revision(&h)?)), &[])
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/v2/admin/promotions/{id}",tag="promotions",operation_id="retirePromotion",
    params(("id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn retire<S: Promotions>(
    State(promotions): State<S>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &h, Some(key), &())?;
    promotions.retire_promotion(cmd, key, revision(&h)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes<S: Promotions>(promotions: S) -> Router {
    Router::new()
        .route(
            "/admin/promotions",
            route_get(list::<S>)
                .post(create::<S>)
                .with_state(promotions.clone()),
        )
        .route(
            "/admin/promotions/{id}",
            route_get(get::<S>)
                .put(edit::<S>)
                .delete(retire::<S>)
                .with_state(promotions.clone()),
        )
        .route(
            "/admin/promotions/{id}/uses",
            route_get(uses::<S>).with_state(promotions),
        )
}
