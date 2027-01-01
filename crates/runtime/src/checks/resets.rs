use crate::{Error, sealing::Sealer, upstream::Connections};
use application::{
    resets::{CreditOffer, Credits},
    write::{AuthenticatedWrite, Failure},
};
use providers::{
    oauth::{Provider, Tokens},
    resets::Credit,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use storage::pg::resets::ResetAuthorization;

#[derive(Clone)]
pub struct Transport {
    pub connections: Arc<Connections>,
    pub sealing: Arc<Sealer>,
}

#[derive(Clone)]
pub struct Offers {
    pub account_egress: storage::PgAccountEgress,
    pub transport: Option<Transport>,
    pub proxy_routes: storage::ProxyRoutes,
    pub resets: storage::PgResets,
    pub results: storage::PgOperationResults,
}
struct Offer {
    authorization: ResetAuthorization,
    provider: Provider,
    tokens: Tokens,
    credit: Option<Credit>,
}

impl Offer {
    async fn fetch(offers: &Offers, id: i64) -> Result<Self, Error> {
        let config = offers.transport.as_ref().ok_or(Error::Unsatisfied)?;
        let authorization = offers.resets.reset_authorization(id).await?;
        let auth = &authorization.auth;
        let source = config
            .connections
            .oauth
            .get(&auth.provider)
            .ok_or(Error::Unsatisfied)?;
        let tokens = config.sealing.tokens(id, source, auth.sealed.clone())?;
        let (provider, _) = config
            .connections
            .routed(
                &offers.proxy_routes,
                source,
                &offers
                    .account_egress
                    .egress(id.try_into().map_err(|_| Error::NotFound)?)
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
        Some(hex::encode(Sha256::digest(format!(
            "reset/{}/{}/{}/{}",
            self.authorization.auth.account_id, self.authorization.binding_id, c.grant, c.remaining
        ))))
    }
}

impl Credits for Offers {
    async fn credit(&self, id: i64) -> Result<CreditOffer, Failure> {
        let offer = Offer::fetch(self, id).await.map_err(failure)?;
        Ok(CreditOffer {
            ticket: offer.ticket(),
            remaining: offer.credit.map_or(0, |credit| credit.remaining),
        })
    }

    async fn redeem(
        &self,
        cmd: AuthenticatedWrite,
        account: i64,
        ticket: String,
    ) -> Result<String, Failure> {
        if let Some(id) = self.results.replay_reset(&cmd).await? {
            return Ok(self.resets.reset_outcome(id).await?);
        }
        let offer = Offer::fetch(self, account).await.map_err(failure)?;
        if offer.ticket().as_ref() != Some(&ticket) {
            return Err(Failure::Conflict);
        }
        let credit = offer.credit.ok_or(Failure::Conflict)?;
        let (id, fresh) = self
            .resets
            .claim_reset(cmd, &offer.authorization.auth, &ticket)
            .await?;
        if fresh {
            let outcome = offer
                .provider
                .redeem(&offer.tokens, credit, &ticket)
                .await
                .unwrap_or("review");
            self.resets.finish_reset(id, outcome).await?;
        }
        Ok(self.resets.reset_outcome(id).await?)
    }
}

fn failure(error: Error) -> Failure {
    match error {
        Error::InvalidInput => Failure::Invalid,
        Error::Unauthenticated => Failure::Authentication,
        Error::Forbidden => Failure::Forbidden,
        Error::NotFound => Failure::Missing,
        Error::Conflict => Failure::Conflict,
        Error::RevisionMismatch => Failure::Stale,
        Error::Unsatisfied => Failure::Denied,
        Error::RateLimited => Failure::Rate,
        _ => Failure::Unavailable,
    }
}
