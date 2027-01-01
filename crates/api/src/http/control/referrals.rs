use crate::http::{
    dto::{Money, usd_amount},
    error::{Error, ErrorEnvelope},
    session::{User, digest},
    write::{authenticated, id, text, typed_id},
};
use application::rebates::{Payouts, Read, Rules};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::HeaderMap,
    routing::{get, post, put},
};
use commerce::rebate::{self, Destination};
use core_types::UserId;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, ToSchema)]
pub struct Affiliate {
    user_id: String,
    name: String,
    code: Option<String>,
    basis_points: i32,
    freeze_hours: i32,
    revision: String,
    invited: i64,
    available: String,
    frozen: String,
    earnings: String,
}

impl From<rebate::Affiliate> for Affiliate {
    fn from(row: rebate::Affiliate) -> Self {
        Self {
            user_id: row.user_id.to_string(),
            revision: row.revision.to_string(),
            name: row.name,
            code: row.code,
            basis_points: row.basis_points,
            freeze_hours: row.freeze_hours,
            invited: row.invited,
            available: row.available,
            frozen: row.frozen,
            earnings: row.earnings,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct Earning {
    id: String,
    kind: String,
    amount: String,
    available_at: String,
    created_at: String,
}

impl From<rebate::Earning> for Earning {
    fn from(row: rebate::Earning) -> Self {
        Self {
            id: row.id.to_string(),
            kind: row.kind,
            amount: row.amount,
            available_at: row.available_at,
            created_at: row.created_at,
        }
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AffiliateRule {
    user_id: String,
    revision: String,
    code: Option<String>,
    basis_points: i32,
    freeze_hours: i32,
}

impl From<AffiliateRule> for rebate::Rule {
    fn from(body: AffiliateRule) -> Self {
        Self {
            user_id: body.user_id,
            revision: body.revision,
            code: body.code,
            basis_points: body.basis_points,
            freeze_hours: body.freeze_hours,
        }
    }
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

#[utoipa::path(get,path="/api/v2/me/referrals",tag="referrals",operation_id="myReferrals",params(AffiliateQuery),
 responses((status=200,body=ReferralView),(status="default",body=ErrorEnvelope)))]
pub async fn mine<S: Read>(
    State(affiliates): State<S>,
    User(actor): User,
    Query(q): Query<AffiliateQuery>,
) -> Result<Json<ReferralView>> {
    let user: UserId = actor.id.try_into()?;
    let summary = affiliates
        .affiliates(Some(user), None, "")
        .await?
        .pop()
        .ok_or(Error::NotFound)?;
    let history = affiliates
        .earnings(user, q.cursor.as_deref().map(id).transpose()?)
        .await?;
    Ok(Json(ReferralView {
        summary: summary.into(),
        history: history.into_iter().map(Earning::from).collect(),
    }))
}

#[utoipa::path(post,path="/api/v2/me/referrals",tag="referrals",operation_id="transferRebate",params(("Idempotency-Key"=String,Header)),request_body=Money,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn transfer<S: Payouts>(
    State(payouts): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Money>,
) -> Result<Json<String>> {
    let cmd = authenticated(&actor, &h, None, &body)?;
    Ok(Json(
        payouts
            .cash_out(cmd, usd_amount(body)?, Destination::Wallet)
            .await?
            .to_string(),
    ))
}

#[utoipa::path(get,path="/api/v2/admin/affiliates",tag="referrals",operation_id="affiliates",params(AffiliateQuery),
 responses((status=200,body=[Affiliate]),(status="default",body=ErrorEnvelope)))]
pub async fn list<S: Read>(
    State(affiliates): State<S>,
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
            .await?
            .into_iter()
            .map(Affiliate::from)
            .collect(),
    ))
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleChanges {
    rules: Vec<AffiliateRule>,
    reason: String,
}

#[utoipa::path(put,path="/api/v2/admin/affiliates",tag="referrals",operation_id="setAffiliates",params(("Idempotency-Key"=String,Header)),request_body=RuleChanges,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn rules<S: Rules>(
    State(rules): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<RuleChanges>,
) -> Result<Json<String>> {
    let cmd = authenticated(&actor, &h, None, &body)?;
    Ok(Json(
        rules
            .affiliate_rules(
                cmd,
                body.rules.into_iter().map(Into::into).collect(),
                text(body.reason)?,
            )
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

#[utoipa::path(post,path="/api/v2/admin/affiliates/payout",tag="referrals",operation_id="recordPayout",params(("Idempotency-Key"=String,Header)),request_body=Payout,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn payout<S: Payouts>(
    State(payouts): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Payout>,
) -> Result<Json<String>> {
    actor.require("payout")?;
    if !body.confirmed {
        return Err(Error::PreconditionRequired);
    }
    let cmd = authenticated(&actor, &h, None, &body)?;
    let receipt = digest(text(body.receipt)?.trim());
    Ok(Json(
        payouts
            .cash_out(
                cmd,
                usd_amount(body.amount)?,
                Destination::Offline {
                    owner: typed_id(&body.user_id)?,
                    receipt,
                },
            )
            .await?
            .to_string(),
    ))
}

pub fn routes<R: Read, W: Rules, P: Payouts>(read: R, write: W, payouts: P) -> Router {
    Router::new()
        .route(
            "/me/referrals",
            get(mine::<R>)
                .with_state(read.clone())
                .merge(post(transfer::<P>).with_state(payouts.clone())),
        )
        .route(
            "/admin/affiliates",
            get(list::<R>)
                .with_state(read)
                .merge(put(rules::<W>).with_state(write)),
        )
        .route(
            "/admin/affiliates/payout",
            post(payout::<P>).with_state(payouts),
        )
}
