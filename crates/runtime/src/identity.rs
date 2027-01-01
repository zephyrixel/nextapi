use application::registration::{ExternalPolicy, Purpose};
use providers::oauth::Provider;
use rand::{Rng, rngs::OsRng};
use sha2::{Digest, Sha256};
use storage::{PgCatalog, PgIdentity, PgMembers, PgOAuth, pg::oauth::Flow};

use crate::{Error, checks::Authorization, sealing::Sealer, upstream::Connections};

pub struct Start<'a> {
    pub identity: &'a PgIdentity,
    pub catalog: &'a PgCatalog,
    pub oauth: &'a PgOAuth,
    pub connections: &'a Connections,
    pub sealing: &'a Sealer,
    pub policy: &'a ExternalPolicy,
}

pub struct FlowStart {
    pub url: String,
    pub browser: String,
    pub callback: String,
}

pub struct Callback<'a> {
    pub identity: &'a PgIdentity,
    pub oauth: &'a PgOAuth,
    pub members: &'a PgMembers,
    pub connections: &'a Connections,
    pub sealing: &'a Sealer,
    pub authorization: Authorization<'a>,
    pub policy: &'a ExternalPolicy,
}

pub enum SessionEffect {
    Unchanged,
    Issue {
        user: i64,
        revision: i64,
        generation: i64,
    },
}

pub struct FlowEnd {
    pub effect: SessionEffect,
    pub redirect: String,
}

impl Start<'_> {
    pub async fn run(
        &self,
        name: &str,
        purpose: Purpose,
        return_path: Option<String>,
        session_digest: impl FnOnce() -> Result<Vec<u8>, Error>,
    ) -> Result<FlowStart, Error> {
        let provider = self.connections.oauth.get(name).ok_or(Error::NotFound)?;
        if provider.direct() {
            return Err(Error::Unsatisfied);
        }
        if let Some(path) = return_path.as_deref()
            && (provider.upstream().is_some()
                || !matches!(
                    path,
                    "/auth/callback" | "/profile" | "/dashboard" | "/purchase"
                ))
        {
            return Err(Error::InvalidInput);
        }
        let register = matches!(purpose, Purpose::Register { .. });
        let (session, account) = match (purpose, provider.upstream()) {
            (Purpose::Login { terms_revision } | Purpose::Register { terms_revision }, None) => {
                self.policy
                    .start(terms_revision.as_deref(), register, provider.registration())?;
                (None, None)
            }
            (Purpose::Bind, None) => {
                let session = session_digest()?;
                self.identity.load(&session).await?;
                (Some(session), None)
            }
            (Purpose::Account { account_id }, Some(platform)) => {
                let session = session_digest()?;
                if !self.identity.load(&session).await?.admin {
                    return Err(Error::Forbidden);
                }
                let account: i64 = account_id
                    .parse()
                    .ok()
                    .filter(|id| *id > 0)
                    .ok_or(Error::InvalidInput)?;
                if !self
                    .catalog
                    .accounts(Some(account.try_into()?))
                    .await?
                    .iter()
                    .any(|row| {
                        row.enabled
                            && !row.direct
                            && row.parent_id.is_none()
                            && row.platform == platform
                    })
                {
                    return Err(Error::Unsatisfied);
                }
                (Some(session), Some(account))
            }
            _ => return Err(Error::InvalidInput),
        };
        let [state, browser, verifier] =
            std::array::from_fn(|_| hex::encode(OsRng.r#gen::<[u8; 32]>()));
        let url = provider.authorize(&state, &verifier).into();
        self.oauth
            .start_flow(
                &Sha256::digest(state.as_bytes()),
                &Sha256::digest(browser.as_bytes()),
                Flow {
                    provider: flow_namespace(name, provider, self.policy),
                    verifier: self.sealing.seal(state.as_bytes(), verifier.into_bytes())?,
                    session_digest: session,
                    account_id: account,
                    register,
                    return_path,
                },
            )
            .await?;
        Ok(FlowStart {
            url,
            browser,
            callback: provider.callback().to_string(),
        })
    }
}

pub struct ReturnedFlow<'a> {
    pub name: &'a str,
    pub state: &'a str,
    pub browser: &'a str,
    pub code: Option<&'a str>,
    pub denied: bool,
}

impl Callback<'_> {
    pub async fn run(
        &self,
        provider: &Provider,
        returned: ReturnedFlow<'_>,
        current_session: impl FnOnce() -> Result<Option<Vec<u8>>, Error>,
    ) -> Result<FlowEnd, Error> {
        let ReturnedFlow {
            name,
            state,
            browser,
            code,
            denied,
        } = returned;
        let mut flow = self
            .oauth
            .take_flow(
                &Sha256::digest(state.as_bytes()),
                &Sha256::digest(browser.as_bytes()),
                &flow_namespace(name, provider, self.policy),
            )
            .await?;
        if let Some(session) = &flow.session_digest {
            if current_session()?.is_some_and(|current| current != *session) {
                return Err(Error::Unauthenticated);
            }
            let actor = self.identity.load(session).await?;
            if flow.account_id.is_some() && !actor.admin {
                return Err(Error::Forbidden);
            }
        }
        if denied {
            return Err(Error::Forbidden);
        }
        let code = code
            .filter(|value| !value.is_empty())
            .ok_or(Error::Forbidden)?;
        let verifier =
            std::str::from_utf8(self.sealing.open(state.as_bytes(), &mut flow.verifier)?)
                .map_err(|_| Error::Unavailable)?;
        if provider.upstream().is_some() {
            let account = flow.account_id.ok_or(Error::Forbidden)?;
            let session = flow.session_digest.ok_or(Error::Unauthenticated)?;
            self.authorization
                .finish(
                    self.connections,
                    self.sealing,
                    provider,
                    crate::checks::AccountCallback {
                        name,
                        account,
                        session: &session,
                        code,
                        state,
                        verifier,
                    },
                )
                .await?;
            return Ok(FlowEnd {
                effect: SessionEffect::Unchanged,
                redirect: "/admin/accounts".into(),
            });
        }
        let external = provider.identity(code, state, verifier).await?;
        let namespace = provider.namespace();
        let effect = if let Some(session) = flow.session_digest {
            self.oauth
                .bind_identity(
                    &session,
                    &namespace,
                    &external.subject,
                    self.policy.first_binding_group,
                    external.organization,
                )
                .await?;
            SessionEffect::Unchanged
        } else {
            self.policy
                .finish(flow.register, provider.registration(), provider.social())?;
            let (user, revision, generation) = self
                .oauth
                .external_login(
                    &namespace,
                    &external.subject,
                    flow.register,
                    external.display,
                    self.policy.external_group,
                    external.organization,
                )
                .await?;
            if let Some(revision) = &self.policy.terms_revision {
                self.members.login_consent(user, revision).await?;
            }
            SessionEffect::Issue {
                user,
                revision,
                generation,
            }
        };
        Ok(FlowEnd {
            effect,
            redirect: flow.return_path.unwrap_or_else(|| "/auth/callback".into()),
        })
    }
}

fn flow_namespace(name: &str, provider: &Provider, policy: &ExternalPolicy) -> String {
    format!(
        "{name}/{}/{}",
        provider.namespace(),
        policy.terms_revision.as_deref().unwrap_or_default()
    )
}

pub mod password;
