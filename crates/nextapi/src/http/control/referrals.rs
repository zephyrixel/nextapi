use crate::http::dto::Money;
use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use core_types::UserId;
use serde::{Deserialize, Serialize};
use storage::pg::affiliates::*;
use utoipa::{IntoParams, ToSchema};

#[derive(Serialize, ToSchema)]
pub struct ReferralView {
    summary: Affiliate,
    history: Vec<Earning>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
pub struct AffiliateQuery {
    cursor: Option<String>,
    search: Option<String>,
}

#[utoipa::path(get,path="/api/v2/me/referrals",operation_id="myReferrals",params(AffiliateQuery),
 responses((status=200,body=ReferralView),(status="default",body=ErrorEnvelope)))]
pub async fn mine(
    State(affiliates): State<storage::PgAffiliates>,
    User(actor): User,
    Query(q): Query<AffiliateQuery>,
) -> Result<Json<ReferralView>> {
    let user: UserId = actor.id.try_into()?;
    let summary = affiliates
        .affiliates(Some(user), None, "")
        .await?
        .pop()
        .ok_or(ErrorCode::NotFound)?;
    let history = affiliates
        .earnings(user, q.cursor.as_deref().map(id).transpose()?)
        .await?;
    Ok(Json(ReferralView { summary, history }))
}

#[utoipa::path(post,path="/api/v2/me/referrals",operation_id="transferRebate",params(("Idempotency-Key"=String,Header)),request_body=Money,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn transfer(
    State(payouts): State<storage::PgPayouts>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Money>,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "transfer_rebate", None, &body)?;
    Ok(Json(
        payouts
            .cash_out(cmd, amount(body)?, Destination::Wallet)
            .await?
            .to_string(),
    ))
}

#[utoipa::path(get,path="/api/v2/admin/affiliates",operation_id="affiliates",params(AffiliateQuery),
 responses((status=200,body=[Affiliate]),(status="default",body=ErrorEnvelope)))]
pub async fn list(
    State(affiliates): State<storage::PgAffiliates>,
    User(actor): User,
    Query(q): Query<AffiliateQuery>,
) -> Result<Json<Vec<Affiliate>>> {
    actor.require("affiliates")?;
    Ok(Json(
        affiliates
            .affiliates(
                None,
                q.cursor
                    .as_deref()
                    .map(id)
                    .transpose()?
                    .map(UserId::try_from)
                    .transpose()?,
                q.search.as_deref().unwrap_or("").trim(),
            )
            .await?,
    ))
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleChanges {
    rules: Vec<AffiliateRule>,
    reason: String,
}

#[utoipa::path(put,path="/api/v2/admin/affiliates",operation_id="setAffiliates",params(("Idempotency-Key"=String,Header)),request_body=RuleChanges,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn rules(
    State(rules): State<storage::PgAffiliateRules>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<RuleChanges>,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "affiliates", None, &body)?;
    Ok(Json(
        rules
            .affiliate_rules(cmd, body.rules, text(body.reason)?)
            .await?
            .to_string(),
    ))
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Payout {
    user_id: String,
    amount: Money,
    confirmed: bool,
    receipt: String,
}

#[utoipa::path(post,path="/api/v2/admin/affiliates/payout",operation_id="recordPayout",params(("Idempotency-Key"=String,Header)),request_body=Payout,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn payout(
    State(payouts): State<storage::PgPayouts>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Payout>,
) -> Result<Json<String>> {
    actor.require("payout")?;
    if !body.confirmed {
        return Err(ErrorCode::PreconditionRequired);
    }
    let cmd = command(&actor, &h, "payout", None, &body)?;
    let receipt = digest(text(body.receipt)?.trim());
    Ok(Json(
        payouts
            .cash_out(
                cmd,
                amount(body.amount)?,
                Destination::Offline {
                    owner: typed_id(&body.user_id)?,
                    receipt,
                },
            )
            .await?
            .to_string(),
    ))
}
