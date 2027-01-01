use crate::http::common::*;
use access::Actor;
use api::http::control::sessions;

#[derive(Clone)]
pub(crate) struct Issuer {
    pub(crate) identity: storage::PgIdentity,
    pub(crate) members: storage::PgMembers,
    pub(crate) integrations: crate::integrations::Configured,
    pub(crate) origin: String,
}
pub(crate) async fn issue(
    issuer: &Issuer,
    user: i64,
    revision: i64,
    old: Option<Vec<u8>>,
    generation: Option<i64>,
) -> Result<Response> {
    let status = if old.is_some() {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let (actor, value) = issue_session(
        issuer,
        access::session::SessionRequest {
            user,
            revision,
            generation,
            replace: old,
        },
    )
    .await?;
    Ok(sessions::authenticated(
        actor,
        &value,
        &issuer.origin,
        status,
    ))
}

pub(in crate::http) async fn issue_session(
    issuer: &Issuer,
    request: access::session::SessionRequest,
) -> std::result::Result<(Actor, String), application::write::Failure> {
    runtime::identity::password::issue(
        &issuer.identity,
        &issuer.members,
        issuer
            .integrations
            .as_ref()
            .is_some_and(|c| c.publication.admin_only),
        request,
    )
    .await
}

#[derive(Clone)]
pub(crate) struct Sessions {
    pub(crate) login: runtime::identity::password::Login,
    pub(crate) outbox: super::accounts::Outbox,
    pub(crate) issuer: Issuer,
}

impl application::login::Sessions for Sessions {
    async fn password(
        &self,
        input: application::login::Password,
        locale: &'static str,
    ) -> std::result::Result<application::login::Outcome, application::write::Failure> {
        use application::login::Outcome;
        use runtime::identity::password::{Attempt, Outcome as Auth};
        let config = self.outbox.integrations.as_ref();
        if let Some(cfg) = config {
            cfg.publication.check(input.terms_revision.as_deref())?;
        }
        let mailer = config.and_then(|i| i.email.as_ref());
        let attempt = Attempt {
            name: input.name,
            password: input.password,
            terms_revision: input.terms_revision,
            confirm_email: mailer.is_some_and(|m| m.config.confirm_login),
        };
        Ok(
            match self
                .login
                .authenticate(attempt, |name| mailer.and_then(|m| m.address(name)))
                .await?
            {
                Auth::Factor { flow_id } => Outcome::Factor { flow_id },
                Auth::ConfirmEmail {
                    address,
                    generation,
                } => {
                    let flow_id = random_value();
                    self.outbox
                        .queue("login", &address, Some(generation), &flow_id, locale)
                        .await?;
                    Outcome::ConfirmEmail { flow_id }
                }
                Auth::Issue {
                    user,
                    revision,
                    generation,
                } => {
                    let (actor, value) = self
                        .issue(access::session::SessionRequest {
                            user,
                            revision,
                            generation: Some(generation),
                            replace: None,
                        })
                        .await?;
                    Outcome::Authenticated {
                        actor: Box::new(actor),
                        value,
                    }
                }
            },
        )
    }

    async fn issue(
        &self,
        request: access::session::SessionRequest,
    ) -> std::result::Result<(Actor, String), application::write::Failure> {
        issue_session(&self.issuer, request).await
    }

    async fn logout(
        &self,
        digest: Vec<u8>,
    ) -> std::result::Result<(), application::write::Failure> {
        Ok(self.issuer.identity.logout(&digest).await?)
    }
}
