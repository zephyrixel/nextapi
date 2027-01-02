use super::monitor::ProxyPolicy;
use crate::{Error, error::oauth, upstream::Transport};
use application::{
    resources::{
        self, Authorization, Policy, Replacement,
        transfer::{Preview, Transfer},
    },
    write::AuthenticatedWrite,
};
use providers::oauth::Tokens;
use storage::PgGovernance;

#[derive(Clone)]
pub struct Imports {
    pub proxies: ProxyPolicy,
    pub governance: PgGovernance,
}
impl Imports {
    async fn validate(&self, batch: &Transfer) -> Result<(), Error> {
        let policy = &self.proxies;
        for (name, groups) in
            batch.plan(|name| policy.supports(name), |t, f| policy.groups(t, f))?
        {
            policy.check(name, &groups).await?;
        }
        Ok(())
    }

    pub async fn preview(
        self,
        (write, batch): (AuthenticatedWrite, Transfer),
    ) -> Result<Preview, Error> {
        self.validate(&batch).await?;
        Ok(self
            .governance
            .preview_resources(write.actor.try_into()?, write.fingerprint(), &batch)
            .await?)
    }

    pub async fn apply(
        self,
        (write, id, batch): (AuthenticatedWrite, i64, Transfer),
    ) -> Result<i64, Error> {
        self.validate(&batch).await?;
        Ok(self.governance.import_resources(write, id, batch).await?)
    }
}

pub async fn replace(
    (clients, governance): (Option<Transport>, PgGovernance),
    (write, batch): (AuthenticatedWrite, Vec<Authorization<Tokens>>),
) -> Result<i64, Error> {
    let clients = clients.ok_or(Error::Denied)?;
    let mut rows = Vec::with_capacity(batch.len());
    for grant in resources::replacements(batch)? {
        let provider = clients
            .connections
            .oauth
            .get(&grant.provider)
            .ok_or(Error::Invalid)?;
        let platform = provider.upstream().ok_or(Error::Invalid)?;
        let expires = grant
            .material
            .import_expiry(chrono::Utc::now())
            .map_err(oauth)?;
        let sealed =
            super::seal_account(&clients.sealing, grant.account, provider, &grant.material)?;
        rows.push(Replacement {
            account: grant.account,
            revision: grant.revision,
            provider: grant.provider,
            platform: platform.into(),
            expires,
            sealed,
        });
    }
    Ok(governance.replace_authorizations(write, rows).await?)
}

pub async fn save_policy(
    governance: PgGovernance,
    (write, account, revision, policy): (AuthenticatedWrite, i64, i64, Policy),
) -> Result<(), Error> {
    providers::oauth::override_headers(&policy.headers, i64::MAX, i64::MAX).map_err(oauth)?;
    policy.validate_rate()?;
    governance
        .set_account_policy(write, account, revision, policy)
        .await?;
    Ok(())
}
