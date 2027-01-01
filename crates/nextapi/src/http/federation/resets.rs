use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use providers::{
    oauth::{Provider, Tokens},
    resets::Credit,
};
use serde::{Deserialize, Serialize};
use storage::pg::resets::ResetAuthorization;
use utoipa::ToSchema;

#[derive(Clone)]
pub(crate) struct Offers {
    pub(crate) account_egress: storage::PgAccountEgress,
    pub(crate) integrations: crate::integrations::Configured,
    pub(crate) proxy_routes: storage::ProxyRoutes,
    pub(crate) resets: storage::PgResets,
}
#[derive(Serialize, ToSchema)]
pub struct ResetOffer {
    remaining: u32,
    ticket: Option<String>,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResetConfirmation {
    ticket: String,
    confirm: bool,
}

#[derive(Serialize, ToSchema)]
pub struct ResetResult {
    outcome: String,
}

struct Offer {
    authorization: ResetAuthorization,
    provider: Provider,
    tokens: Tokens,
    credit: Option<Credit>,
}

impl Offer {
    async fn fetch(offers: &Offers, id: i64) -> Result<Self> {
        let config = offers.integrations.as_ref().ok_or(ErrorCode::Unsatisfied)?;
        let authorization = offers.resets.reset_authorization(id).await?;
        let auth = &authorization.auth;
        let source = config
            .connections
            .oauth
            .get(&auth.provider)
            .ok_or(ErrorCode::Unsatisfied)?;
        let tokens = config.sealing.tokens(id, source, auth.sealed.clone())?;
        let (provider, _) = config
            .connections
            .routed(
                &offers.proxy_routes,
                source,
                &offers
                    .account_egress
                    .egress(id.try_into().map_err(|_| ErrorCode::NotFound)?)
                    .await?,
            )
            .await?;
        let credit = provider.credit(&tokens).await?;
        Ok(Self {
            authorization,
            provider,
            tokens,
            credit,
        })
    }
    fn ticket(&self) -> Option<String> {
        let c = self.credit.as_ref()?;
        Some(hex::encode(digest(format!(
            "reset/{}/{}/{}/{}",
            self.authorization.auth.account_id, self.authorization.binding_id, c.grant, c.remaining
        ))))
    }
}

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}/reset-credit",operation_id="getResetCredit",
params(("id"=String,Path)),responses((status=200,body=ResetOffer),(status="default",body=ErrorEnvelope)))]
pub async fn get(
    State(offers): State<Offers>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<ResetOffer>> {
    let offer = Offer::fetch(&offers, id).await?;
    Ok(Json(ResetOffer {
        ticket: offer.ticket(),
        remaining: offer.credit.map_or(0, |c| c.remaining),
    }))
}

#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/reset-credit",operation_id="redeemResetCredit",
params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=ResetConfirmation,
responses((status=200,body=ResetResult),(status="default",body=ErrorEnvelope)))]
pub async fn redeem(
    State((offers, operation_results)): State<(Offers, storage::PgOperationResults)>,
    Admin(actor): Admin,
    Path(account): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<ResetConfirmation>,
) -> Result<Json<ResetResult>> {
    if !body.confirm || body.ticket.len() != 64 {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = authenticated_write(&actor, &headers, None, &(account, &body))?;
    if let Some(id) = operation_results.replay_reset(&cmd).await? {
        return Ok(Json(ResetResult {
            outcome: offers.resets.reset_outcome(id).await?,
        }));
    }
    let offer = Offer::fetch(&offers, account).await?;
    if offer.ticket().as_ref() != Some(&body.ticket) {
        return Err(ErrorCode::Conflict);
    }
    let credit = offer.credit.ok_or(ErrorCode::Conflict)?;
    let (id, fresh) = offers
        .resets
        .claim_reset(cmd, &offer.authorization.auth, &body.ticket)
        .await?;
    if fresh {
        let outcome = offer
            .provider
            .redeem(&offer.tokens, credit, &body.ticket)
            .await
            .unwrap_or("review");
        offers.resets.finish_reset(id, outcome).await?;
    }
    Ok(Json(ResetResult {
        outcome: offers.resets.reset_outcome(id).await?,
    }))
}
