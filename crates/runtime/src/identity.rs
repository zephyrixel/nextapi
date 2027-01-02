use crate::{Error, checks::Authorization, error::oauth, sealing::Sealer, upstream::Connections};
use application::{
    catalog::Read as _,
    registration::{
        Association, BrowserProvider, ExternalBegin, ExternalPolicy, ExternalReturn, FlowEnd,
        FlowStart, PendingFlow, ReturnedFlow, StartAction,
    },
};
use providers::oauth::Provider;
use rand::{Rng, rngs::OsRng};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use storage::{PgCatalog, PgIdentity, PgOAuth};

pub struct Federation {
    pub connections: Arc<Connections>,
    pub sealing: Arc<Sealer>,
    pub policy: ExternalPolicy,
    pub origin: String,
}
impl Federation {
    pub fn issuers(&self) -> application::registration::Issuers {
        self.connections
            .oauth
            .iter()
            .filter(|(_, provider)| provider.upstream().is_none())
            .map(|(name, provider)| (name.clone(), provider.namespace()))
            .collect()
    }
}

#[derive(Clone)]
pub struct Start {
    pub identity: PgIdentity,
    pub catalog: PgCatalog,
    pub oauth: PgOAuth,
    pub federation: Option<Arc<Federation>>,
}

#[derive(Clone)]
pub struct Callback {
    pub issuer: sessions::Issuer,
    pub oauth: PgOAuth,
    pub federation: Option<Arc<Federation>>,
    pub authorization: Authorization,
}

impl Start {
    pub async fn run(self, input: ExternalBegin) -> Result<FlowStart, Error> {
        let config = self.federation.as_deref().ok_or(Error::Missing)?;
        let ExternalBegin {
            name,
            purpose,
            return_path,
            session,
        } = input;
        let provider = config.connections.oauth.get(&name).ok_or(Error::Missing)?;
        let kind = BrowserProvider::select(provider.direct(), provider.upstream().is_some())?;
        let return_path = return_path?;
        let action = config.policy.purpose(
            purpose,
            kind,
            return_path.is_some(),
            provider.registration(),
        )?;
        let (session, account, register) = match action {
            StartAction::Anonymous { register } => (None, None, register),
            StartAction::Bind => {
                let session = session?;
                self.identity.load(&session).await?;
                (Some(session), None, false)
            }
            StartAction::Account(id) => {
                let session = session?;
                let actor = self.identity.load(&session).await?;
                access::session::ConsolePolicy::admin(&actor).map_err(|_| Error::Forbidden)?;
                let accounts = self.catalog.accounts(Some(id.try_into()?)).await?;
                if !accounts.iter().any(|a| {
                    pool::resources::can_authorize(
                        a.enabled,
                        a.direct,
                        a.parent_id.is_some(),
                        provider.upstream() == Some(a.platform.as_str()),
                    )
                }) {
                    return Err(Error::Denied);
                }
                (Some(session), Some(id), false)
            }
        };
        let [state, browser, verifier] =
            std::array::from_fn(|_| hex::encode(OsRng.r#gen::<[u8; 32]>()));
        let url = provider.authorize(&state, &verifier).into();
        self.oauth
            .start_flow(
                &Sha256::digest(state.as_bytes()),
                &Sha256::digest(browser.as_bytes()),
                PendingFlow {
                    provider: flow_namespace(&name, provider, &config.policy),
                    verifier: config
                        .sealing
                        .seal(state.as_bytes(), verifier.into_bytes())?,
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

impl Callback {
    pub async fn run(self, input: ExternalReturn) -> Result<FlowEnd, Error> {
        let config = self.federation.as_deref().ok_or(Error::Missing)?;
        let provider = config
            .connections
            .oauth
            .get(&input.flow.name)
            .ok_or(Error::Missing)?;
        if provider.callback().strip_prefix(&config.origin) != Some(input.path.as_str()) {
            return Err(Error::Missing);
        }
        let returned = &input.flow;
        let ReturnedFlow {
            name,
            state,
            browser,
            code,
            denied,
        } = returned;
        let browser = browser.as_ref().map_err(|_| Error::Authentication)?;
        let mut flow = self
            .oauth
            .take_flow(
                &Sha256::digest(state.as_bytes()),
                &Sha256::digest(browser.as_bytes()),
                &flow_namespace(name, provider, &config.policy),
            )
            .await?;
        if let Some(session) = flow.bound_session(input.session)? {
            let actor = self.issuer.identity.load(session).await?;
            if flow.account_id.is_some() {
                access::session::ConsolePolicy::admin(&actor).map_err(|_| Error::Forbidden)?;
            }
        }
        if *denied {
            return Err(Error::Forbidden);
        }
        let code = code
            .as_deref()
            .filter(|value| !value.is_empty())
            .ok_or(Error::Forbidden)?;
        let verifier =
            std::str::from_utf8(config.sealing.open(state.as_bytes(), &mut flow.verifier)?)
                .map_err(|_| Error::Unavailable)?;
        if provider.upstream().is_some() {
            let account = flow.account_id.ok_or(Error::Forbidden)?;
            let session = flow.session_digest.ok_or(Error::Authentication)?;
            self.authorization
                .finish(
                    &config.connections,
                    &config.sealing,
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
            return Ok(FlowEnd::AccountAuthorized);
        }
        let external = provider
            .identity(code, state, verifier)
            .await
            .map_err(oauth)?;
        let namespace = provider.namespace();
        let association = config.policy.association(
            flow.session_digest,
            flow.register,
            provider.registration(),
            provider.social(),
        )?;
        let return_path = flow.return_path;
        match association {
            Association::Bind { session, group } => {
                self.oauth
                    .bind_identity(
                        &session,
                        &namespace,
                        &external.subject,
                        group,
                        external.organization,
                    )
                    .await?;
                Ok(FlowEnd::Bound { return_path })
            }
            Association::Login(action) => {
                let (user, revision, generation) = self
                    .oauth
                    .external_login(
                        &namespace,
                        &external.subject,
                        action,
                        external.display,
                        external.organization,
                    )
                    .await?;
                let outcome = self
                    .issuer
                    .finish(
                        access::session::SessionRequest::authenticated(user, revision, generation),
                        config.policy.terms_revision.as_deref(),
                        None,
                        None,
                    )
                    .await?;
                Ok(FlowEnd::Login {
                    outcome,
                    return_path,
                })
            }
        }
    }
}

fn flow_namespace(name: &str, provider: &Provider, policy: &ExternalPolicy) -> String {
    format!(
        "{name}/{}/{}",
        provider.namespace(),
        policy.terms_revision.as_deref().unwrap_or_default()
    )
}

pub mod factors;
pub mod passkeys;
pub mod sessions;

pub mod accounts;
pub mod registration;
