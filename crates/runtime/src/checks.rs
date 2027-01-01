use crate::{Error, upstream::Upstream};
use providers::oauth::Provider;
use storage::{PgAccountBindings, PgAccountEgress, ProxyRoutes};

pub struct Authorization<'a> {
    pub bindings: &'a PgAccountBindings,
    pub egress: &'a PgAccountEgress,
    pub proxies: &'a ProxyRoutes,
}

pub(crate) struct AccountCallback<'a> {
    pub name: &'a str,
    pub account: i64,
    pub session: &'a [u8],
    pub code: &'a str,
    pub state: &'a str,
    pub verifier: &'a str,
}

impl Authorization<'_> {
    pub(crate) async fn finish(
        &self,
        upstream: &Upstream,
        provider: &Provider,
        callback: AccountCallback<'_>,
    ) -> Result<(), Error> {
        let AccountCallback {
            name,
            account,
            session,
            code,
            state,
            verifier,
        } = callback;
        let (provider, _) = upstream
            .routed(
                self.proxies,
                provider,
                &self.egress.egress(account.try_into()?).await?,
            )
            .await?;
        let platform = provider.upstream().ok_or(Error::Forbidden)?;
        let tokens = provider.exchange(code, state, verifier).await?;
        let context = format!("{account}/{}", provider.namespace());
        let sealed = upstream.seal(
            context.as_bytes(),
            serde_json::to_vec(&tokens).map_err(|_| Error::Unavailable)?,
        )?;
        self.bindings
            .authorize_account(
                session,
                platform,
                account.try_into()?,
                name,
                &sealed,
                tokens.expires_at.ok_or(Error::InvalidInput)?,
            )
            .await?;
        Ok(())
    }
}
