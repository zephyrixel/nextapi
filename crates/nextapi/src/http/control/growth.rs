use super::state::{AffiliateRules, Candidates, Payouts, Pricing, ProfileFields, Tariffs};
use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope, Money},
};
use axum::{
    Router,
    routing::{get, post},
};
use core_types::UserId;
use serde::{Deserialize, Serialize};
use storage::pg::{affiliates::*, profiles::*};
use utoipa::{IntoParams, ToSchema};

pub fn routes() -> Router<Services> {
    Router::new()
        .route("/admin/groups/{id}/tariff", get(tariff).put(change_tariff))
        .route("/me/referrals", get(mine).post(transfer))
        .route("/admin/affiliates", get(list).put(rules))
        .route("/admin/affiliates/payout", post(payout))
        .route("/admin/profiles", get(profiles).put(save_profiles))
        .route("/admin/candidates", get(candidates))
}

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
    State(app): State<Services>,
    User(actor): User,
    Query(q): Query<AffiliateQuery>,
) -> Result<Json<ReferralView>> {
    let user: UserId = actor.id.try_into()?;
    let summary = app
        .affiliates
        .affiliates(Some(user), None, "")
        .await?
        .pop()
        .ok_or(ErrorCode::NotFound)?;
    let history = app
        .affiliates
        .earnings(user, q.cursor.as_deref().map(id).transpose()?)
        .await?;
    Ok(Json(ReferralView { summary, history }))
}

#[utoipa::path(post,path="/api/v2/me/referrals",operation_id="transferRebate",params(("Idempotency-Key"=String,Header)),request_body=Money,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn transfer(
    State(Payouts(payouts)): State<Payouts>,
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
    State(app): State<Services>,
    User(actor): User,
    Query(q): Query<AffiliateQuery>,
) -> Result<Json<Vec<Affiliate>>> {
    actor.require("affiliates")?;
    Ok(Json(
        app.affiliates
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
    State(AffiliateRules(rules)): State<AffiliateRules>,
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
    State(Payouts(payouts)): State<Payouts>,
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

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    fields: Vec<ProfileField>,
    values: Vec<Attribute>,
}

#[utoipa::path(get,path="/api/v2/admin/profiles",operation_id="profiles",params(("users"=Option<String>,Query)),
 responses((status=200,body=Profiles),(status="default",body=ErrorEnvelope)))]
pub async fn profiles(
    State(app): State<Services>,
    User(actor): User,
    Query(q): Query<ProfileQuery>,
) -> Result<Json<Profiles>> {
    actor.require("profiles")?;
    let values = if let Some(users) = q.users {
        app.profile_fields
            .attributes(&users.split(',').map(id).collect::<Result<Vec<_>>>()?)
            .await?
    } else {
        vec![]
    };
    Ok(Json(Profiles {
        fields: app.profile_fields.fields().await?,
        values,
    }))
}
#[derive(Deserialize)]
pub struct ProfileQuery {
    users: Option<String>,
}

#[utoipa::path(put,path="/api/v2/admin/profiles",operation_id="saveProfiles",params(("Idempotency-Key"=String,Header)),request_body=Profiles,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn save_profiles(
    State(ProfileFields(profiles)): State<ProfileFields>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Profiles>,
) -> Result<Json<String>> {
    let cmd = command(&actor, &h, "profiles", None, &body)?;
    Ok(Json(
        profiles
            .save_profiles(cmd, body.fields, body.values)
            .await?
            .to_string(),
    ))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
pub struct MatchQuery {
    group_id: String,
    model: String,
}

#[utoipa::path(get,path="/api/v2/admin/candidates",operation_id="scopedCandidates",params(MatchQuery),
 responses((status=200,body=[ScopedCandidate]),(status="default",body=ErrorEnvelope)))]
pub async fn candidates(
    State(Candidates(candidates)): State<Candidates>,
    User(actor): User,
    Query(q): Query<MatchQuery>,
) -> Result<Json<Vec<ScopedCandidate>>> {
    Ok(Json(
        candidates
            .scoped_candidates(&actor, typed_id(&q.group_id)?, text(q.model)?)
            .await?,
    ))
}

use storage::pg::tariffs::Tariff;
#[utoipa::path(get,path="/api/v2/admin/groups/{id}/tariff",operation_id="getTariff",params(("id"=String,Path)),
 responses((status=200,body=Tariff),(status="default",body=ErrorEnvelope)))]
pub async fn tariff(
    State(Tariffs(tariffs)): State<Tariffs>,
    Admin(_): Admin,
    Path(group): Path<String>,
) -> Result<Json<Tariff>> {
    Ok(Json(tariffs.tariff(typed_id(&group)?).await?))
}
#[utoipa::path(put,path="/api/v2/admin/groups/{id}/tariff",operation_id="saveTariff",params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=Tariff,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn change_tariff(
    State(Pricing(pricing)): State<Pricing>,
    Admin(actor): Admin,
    Path(group): Path<String>,
    h: HeaderMap,
    Json(body): Json<Tariff>,
) -> Result<Json<String>> {
    let group: core_types::GroupId = typed_id(&group)?;
    let cmd = command(&actor, &h, "tariff", Some(group.get()), &body)?;
    Ok(Json(
        pricing.save_tariff(cmd, group, body).await?.to_string(),
    ))
}
