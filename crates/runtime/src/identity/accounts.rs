use super::{
    factors::{Confirmation, Verification},
    registration::Email,
    sessions::Issuer,
};
use access::{
    Actor,
    registration::{self, Challenge},
    session::{self, SessionRequest},
};
use application::{
    factors::Sensitive,
    registration::{AccountSecurity, Binding},
    write::{AuthenticatedWrite, Failure},
};
use sha2::{Digest, Sha256};

#[derive(Clone)]
pub struct Security {
    pub verification: Verification,
    pub issuer: Issuer,
    pub accounts: storage::PgAccounts,
    pub budget: std::sync::Arc<tokio::sync::Semaphore>,
}
impl AccountSecurity for Security {
    async fn verify(&self, flow: String, code: String) -> Result<(Actor, String), Failure> {
        let (user, revision, generation) =
            match session::verification(&flow, &code).ok_or(Failure::Authentication)? {
                session::Verification::Factor => {
                    self.verification
                        .verify(Sha256::digest(flow).to_vec(), &code)
                        .await?
                }
                session::Verification::Email => {
                    self.accounts
                        .verify_login(&crate::mail::challenge_digest(&flow, &code))
                        .await?
                }
            };
        self.issuer
            .issue(SessionRequest::authenticated(user, revision, generation))
            .await
    }
    async fn change_password(
        &self,
        actor: &Actor,
        factor: Option<&str>,
        current: String,
        new: String,
    ) -> Result<(), Failure> {
        self.verification.sensitive(actor.id, factor).await?;
        let login = self.issuer.identity.login(&actor.name).await?;
        self.verification
            .waiting
            .throttle_subject("login", actor.id, session::LOGIN_LIMIT)
            .await?;
        let verifier = crate::credentials::password_hash(
            self.budget.clone(),
            new,
            Some((current, login.verifier)),
        )
        .await?;
        Ok(self
            .accounts
            .change_password(actor.id, actor.password_generation, Some(&verifier))
            .await?)
    }
    async fn end_all(&self, actor: &Actor) -> Result<(), Failure> {
        Ok(self
            .accounts
            .change_password(actor.id, actor.password_generation, None)
            .await?)
    }
    async fn unlink(
        &self,
        actor: &Actor,
        factor: Option<&str>,
        cmd: AuthenticatedWrite,
        issuer: &str,
        issuers: &[(String, String)],
    ) -> Result<(), Failure> {
        self.verification.sensitive(actor.id, factor).await?;
        let available: Vec<_> = issuers.iter().map(|(_, issuer)| issuer.clone()).collect();
        Ok(self
            .accounts
            .unlink_identity(cmd, issuer, &available)
            .await?)
    }
}

#[derive(Clone)]
pub struct BindingDriver {
    pub email: Option<Email>,
    pub presence: storage::PgPresence,
    pub confirmation: Confirmation,
    pub verification: Verification,
}
impl BindingDriver {
    pub async fn bind(
        self,
        (actor, raw, binding): (Actor, String, Binding),
    ) -> Result<(), Failure> {
        let email = self.email.as_ref().ok_or(Failure::Denied)?;
        let address = email.policy.binding(&raw)?;
        let flow = actor.id.to_string();
        match binding {
            Binding::Request {
                password,
                session,
                factor,
                locale,
            } => {
                let can_complete = password.is_empty()
                    && self.presence.can_complete_email(&session, actor.id).await?;
                if registration::binding_requires_password(&password, can_complete) {
                    self.confirmation
                        .verify(actor.id, &actor.name, password)
                        .await?;
                }
                self.verification
                    .sensitive(actor.id, factor.as_deref())
                    .await?;
                email
                    .challenges
                    .queue(
                        Challenge::Bind {
                            user: actor.id,
                            generation: actor.password_generation,
                        },
                        &address,
                        &flow,
                        locale,
                    )
                    .await?;
            }
            Binding::Confirm { code } => {
                if !registration::valid_code(&code) {
                    return Err(Failure::Invalid);
                }
                email
                    .challenges
                    .accounts
                    .confirm_binding(
                        actor.id,
                        &address,
                        &crate::mail::challenge_digest(&flow, &code),
                        email.policy.domains.limit,
                    )
                    .await?;
            }
        }
        Ok(())
    }
}
