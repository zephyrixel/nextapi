//! One-time authorization flows and identity callbacks.
pub(crate) mod checks;
use super::{control::identity, dto::ErrorCode};
use api::http::error::Error as HttpError;
use application::{
    login::Outcome,
    registration::{ExternalPolicy, FlowEnd},
};
use providers::oauth::Error;

impl From<Error> for ErrorCode {
    fn from(error: Error) -> Self {
        match error {
            Error::Invalid => Self::InvalidInput,
            Error::Revoked => Self::Unauthenticated,
            Error::Denied => Self::Forbidden,
            Error::Limited => Self::RateLimited,
            Error::Unavailable => Self::Unavailable,
        }
    }
}

pub(super) fn routes(db: &storage::PgPools, issuer: identity::Issuer) -> axum::Router {
    let integrations = issuer.integrations.clone();
    let issuers = integrations.as_ref().map(|cfg| {
        cfg.connections
            .oauth
            .iter()
            .filter(|(_, provider)| provider.upstream().is_none())
            .map(|(name, provider)| (name.clone(), provider.namespace()))
            .collect()
    });
    let oauth = db.oauth();
    let policy = integrations
        .as_ref()
        .map(|cfg| std::sync::Arc::new(registration_policy(cfg)));
    api::http::federation::routes(
        issuer.origin.clone(),
        oauth.clone(),
        issuers,
        {
            let catalog = db.catalog();
            let oauth = oauth.clone();
            let identity = issuer.identity.clone();
            let integrations = integrations.clone();
            let policy = policy.clone();
            move |name, purpose, return_path, session| {
                let (catalog, oauth, identity) = (catalog.clone(), oauth.clone(), identity.clone());
                let (integrations, policy) = (integrations.clone(), policy.clone());
                async move {
                    let config = integrations.as_ref().ok_or(HttpError::NotFound)?;
                    runtime::identity::Start {
                        identity: &identity,
                        catalog: &catalog,
                        oauth: &oauth,
                        connections: &config.connections,
                        sealing: &config.sealing,
                        policy: policy.as_deref().ok_or(HttpError::Unavailable)?,
                    }
                    .run(&name, purpose, return_path, || session.map_err(Into::into))
                    .await
                    .map_err(super::common::runtime_error)
                }
            }
        },
        {
            let bindings = db.account_bindings();
            let egress = db.account_egress();
            let proxies = db.proxy_routes();
            let factors = db.factors();
            move |path: String,
                  flow: application::registration::ReturnedFlow,
                  session: Result<Option<Vec<u8>>, application::write::Failure>| {
                let (bindings, egress, proxies) =
                    (bindings.clone(), egress.clone(), proxies.clone());
                let (issuer, oauth, policy, factors) = (
                    issuer.clone(),
                    oauth.clone(),
                    policy.clone(),
                    factors.clone(),
                );
                async move {
                    let config = issuer.integrations.as_ref().ok_or(HttpError::NotFound)?;
                    let provider = config
                        .connections
                        .oauth
                        .get(&flow.name)
                        .ok_or(HttpError::NotFound)?;
                    if provider.callback().strip_prefix(&issuer.origin) != Some(path.as_str()) {
                        return Err(HttpError::NotFound);
                    }
                    let result = runtime::identity::Callback {
                        identity: &issuer.identity,
                        oauth: &oauth,
                        members: &issuer.members,
                        connections: &config.connections,
                        sealing: &config.sealing,
                        policy: policy.as_deref().ok_or(HttpError::Unavailable)?,
                        authorization: runtime::checks::Authorization {
                            bindings: &bindings,
                            egress: &egress,
                            proxies: &proxies,
                        },
                    }
                    .run(provider, &flow, || session.map_err(Into::into))
                    .await
                    .map_err(super::common::runtime_error)?;
                    let login = match result.effect {
                        runtime::identity::SessionEffect::Unchanged => None,
                        runtime::identity::SessionEffect::Issue {
                            user,
                            revision,
                            generation,
                        } => {
                            let outcome = if let Some(flow_id) =
                                runtime::identity::password::start_factor(
                                    &factors, user, generation,
                                )
                                .await?
                            {
                                Outcome::Factor { flow_id }
                            } else {
                                let (actor, value) = identity::issue_session(
                                    &issuer,
                                    access::session::SessionRequest {
                                        user,
                                        revision,
                                        generation: Some(generation),
                                        replace: None,
                                    },
                                )
                                .await?;
                                Outcome::Authenticated {
                                    actor: Box::new(actor),
                                    value,
                                }
                            };
                            Some(outcome)
                        }
                    };
                    Ok(FlowEnd {
                        login,
                        redirect: result.redirect,
                    })
                }
            }
        },
    )
}

fn registration_policy(config: &crate::integrations::Integrations) -> ExternalPolicy {
    ExternalPolicy {
        admin_only: config.publication.admin_only,
        terms_revision: config.publication.revision(),
        external_group: config.external_groups.registration,
        first_binding_group: config.external_groups.first_binding,
        email_registration_restricted: config.email.as_ref().is_some_and(|mail| {
            application::registration::email_restricts_external(
                mail.config.registration_open,
                mail.config.require_invitation,
                mail.challenge_required(),
                mail.config.registration_terms.is_some(),
            )
        }),
    }
}
