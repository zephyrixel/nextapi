use access::{
    Actor,
    session::{self, LoginStep, SessionRequest},
};
use application::{
    login::{Outcome, Password, Sessions},
    write::Failure,
};
use rand::{Rng, rngs::OsRng};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use storage::{PgFactors, PgIdentity, PgMembers, RedisWaitRoom};
use tokio::sync::Semaphore;

#[derive(Clone)]
pub struct Issuer {
    pub identity: PgIdentity,
    pub members: PgMembers,
    pub factors: PgFactors,
    pub admin_only: bool,
}

impl Issuer {
    pub(super) async fn issue(&self, request: SessionRequest) -> Result<(Actor, String), Failure> {
        let admin = self.admin_only && self.members.is_admin(request.user.try_into()?).await?;
        if !access::site::visible(self.admin_only, admin) {
            return Err(Failure::Forbidden);
        }
        let value = hex::encode(OsRng.r#gen::<[u8; 32]>());
        let actor = self
            .identity
            .issue_request(&request, &Sha256::digest(&value))
            .await?;
        Ok((actor, value))
    }

    pub(super) async fn finish(
        &self,
        request: SessionRequest,
        terms: Option<&str>,
        email: Option<String>,
        challenges: Option<(&crate::mail::Challenges, &str)>,
    ) -> Result<Outcome, Failure> {
        if let Some(revision) = terms {
            self.members.login_consent(request.user, revision).await?;
        }
        let generation = request.generation;
        let factor = start_factor(&self.factors, request.user, generation).await?;
        match session::next_login_step(factor, email) {
            LoginStep::Factor(flow_id) => Ok(Outcome::Factor { flow_id }),
            LoginStep::ConfirmEmail(address) => {
                let flow_id = hex::encode(OsRng.r#gen::<[u8; 32]>());
                let (challenges, locale) = challenges.ok_or(Failure::Denied)?;
                challenges
                    .queue(
                        access::registration::Challenge::Login { generation },
                        &address,
                        &flow_id,
                        locale,
                    )
                    .await?;
                Ok(Outcome::ConfirmEmail { flow_id })
            }
            LoginStep::IssueSession => {
                let (actor, value) = self.issue(request).await?;
                Ok(Outcome::Authenticated {
                    actor: Box::new(actor),
                    value,
                })
            }
        }
    }
}

#[derive(Clone)]
pub struct Login {
    pub issuer: Issuer,
    pub waiting: Arc<RedisWaitRoom>,
    pub budget: Arc<Semaphore>,
    pub terms: application::login::Terms,
    pub email: Option<super::registration::Email>,
}

impl Sessions for Login {
    async fn password(&self, attempt: Password, locale: &'static str) -> Result<Outcome, Failure> {
        attempt.validate(&self.terms)?;
        let permit = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| Failure::Rate)?;
        let identity = &self.issuer.identity;
        let login = match identity.login(&attempt.name).await {
            Err(storage::StorageError::Authentication)
                if session::email_fallback(&attempt.name) =>
            {
                let address = self
                    .email
                    .as_ref()
                    .and_then(|p| p.policy.domains.normalize(&attempt.name))
                    .ok_or(Failure::Authentication)?;
                identity.login(&address).await?
            }
            result => result?,
        };
        self.waiting
            .throttle_subject("login", login.id, session::LOGIN_LIMIT)
            .await?;
        crate::credentials::verify_with_permit(permit, attempt.password, login.verifier).await?;
        let email = self
            .email
            .as_ref()
            .and_then(|mail| mail.policy.login_confirmation(login.verified_email));
        self.issuer
            .finish(
                SessionRequest::authenticated(login.id, login.revision, login.password_generation),
                attempt.terms_revision.as_deref(),
                email,
                self.email.as_ref().map(|mail| (&mail.challenges, locale)),
            )
            .await
    }
    async fn issue(&self, request: SessionRequest) -> Result<(Actor, String), Failure> {
        self.issuer.issue(request).await
    }
    async fn logout(&self, digest: Vec<u8>) -> Result<(), Failure> {
        Ok(self.issuer.identity.logout(&digest).await?)
    }
}

async fn start_factor(
    factors: &PgFactors,
    user: i64,
    generation: i64,
) -> Result<Option<String>, Failure> {
    let flow_id = hex::encode(OsRng.r#gen::<[u8; 32]>());
    let started = factors
        .start_factor(user, generation, Sha256::digest(&flow_id).to_vec())
        .await?;
    Ok(started.then_some(flow_id))
}
