use crate::Error;
use application::{
    resets::{Claim, CreditOffer, Credits, ResetAuthorization, UNCONFIRMED},
    write::{AuthenticatedWrite, Failure},
};
use providers::{
    oauth::{Provider, Tokens},
    resets::Credit,
};
use sha2::{Digest, Sha256};

use crate::upstream::Transport;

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
        let config = offers.transport.as_ref().ok_or(Error::Denied)?;
        let authorization = offers.resets.reset_authorization(id).await?;
        let auth = &authorization.auth;
        let source = config
            .connections
            .oauth
            .get(&auth.provider)
            .ok_or(Error::Denied)?;
        let tokens = config
            .sealing
            .tokens(id, source, auth.sealed.clone())
            .map_err(crate::error::oauth)?;
        let (provider, _) = config
            .connections
            .routed(
                &offers.proxy_routes,
                source,
                &offers
                    .account_egress
                    .egress(id.try_into().map_err(|_| Error::Missing)?)
                    .await?,
            )
            .await
            .map_err(crate::error::oauth)?;
        let credit = provider
            .credit(&tokens)
            .await
            .map_err(crate::error::oauth)?;
        Ok(Self {
            authorization,
            provider,
            tokens,
            credit,
        })
    }
    fn summary(&self) -> CreditOffer {
        let ticket = self.credit.as_ref().map(|credit| {
            hex::encode(Sha256::digest(format!(
                "reset/{}/{}/{}/{}",
                self.authorization.auth.account_id,
                self.authorization.binding_id,
                credit.grant,
                credit.remaining
            )))
        });
        CreditOffer {
            ticket,
            remaining: self.credit.as_ref().map_or(0, |credit| credit.remaining),
        }
    }
}

impl Credits for Offers {
    async fn credit(&self, id: i64) -> Result<CreditOffer, Failure> {
        Ok(Offer::fetch(self, id).await?.summary())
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
        let offer = Offer::fetch(self, account).await?;
        offer.summary().confirm(&ticket)?;
        let credit = offer.credit.ok_or(Failure::Conflict)?;
        let claim = self
            .resets
            .claim_reset(cmd, &offer.authorization.auth, &ticket)
            .await?;
        let id = match claim {
            Claim::Replay(id) => id,
            Claim::Redeem(id) => {
                let outcome = offer
                    .provider
                    .redeem(&offer.tokens, credit, &ticket)
                    .await
                    .unwrap_or(UNCONFIRMED);
                self.resets.finish_reset(id, outcome).await?;
                id
            }
        };
        Ok(self.resets.reset_outcome(id).await?)
    }
}
