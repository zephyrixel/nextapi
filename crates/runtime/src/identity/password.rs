use access::session::{LoginStep, next_login_step, valid_login};
use application::write::Failure;
use rand::{Rng, rngs::OsRng};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use storage::{PgFactors, PgIdentity, PgMembers, RedisWaitRoom};
use tokio::sync::Semaphore;

#[derive(Clone)]
pub struct Login {
    pub identity: PgIdentity,
    pub factors: PgFactors,
    pub members: PgMembers,
    pub waiting: Arc<RedisWaitRoom>,
    pub budget: Arc<Semaphore>,
}

pub struct Attempt {
    pub name: String,
    pub password: String,
    pub terms_revision: Option<String>,
    pub confirm_email: bool,
}

pub enum Outcome {
    Factor {
        flow_id: String,
    },
    ConfirmEmail {
        address: String,
        generation: i64,
    },
    Issue {
        user: i64,
        revision: i64,
        generation: i64,
    },
}

impl Login {
    pub async fn authenticate(
        &self,
        attempt: Attempt,
        email_address: impl FnOnce(&str) -> Option<String>,
    ) -> Result<Outcome, Failure> {
        if !valid_login(&attempt.name, &attempt.password) {
            return Err(Failure::Authentication);
        }
        let permit = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| Failure::Rate)?;
        let login = match self.identity.login(&attempt.name).await {
            Err(storage::StorageError::Authentication) if attempt.name.contains('@') => {
                let address = email_address(&attempt.name).ok_or(Failure::Authentication)?;
                self.identity.login(&address).await?
            }
            result => result?,
        };
        self.waiting.throttle_subject("login", login.id, 20).await?;
        crate::credentials::verify_with_permit(permit, attempt.password, login.verifier).await?;
        if let Some(revision) = attempt.terms_revision {
            self.members.login_consent(login.id, &revision).await?;
        }
        let factor = start_factor(&self.factors, login.id, login.password_generation).await?;
        let verified_email = login.verified_email.filter(|_| attempt.confirm_email);
        Ok(match next_login_step(factor, verified_email) {
            LoginStep::Factor(flow_id) => Outcome::Factor { flow_id },
            LoginStep::ConfirmEmail(address) => Outcome::ConfirmEmail {
                address,
                generation: login.password_generation,
            },
            LoginStep::IssueSession => Outcome::Issue {
                user: login.id,
                revision: login.revision,
                generation: login.password_generation,
            },
        })
    }
}

pub async fn start_factor(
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

pub async fn issue(
    identity: &PgIdentity,
    members: &PgMembers,
    admin_only: bool,
    request: access::session::SessionRequest,
) -> Result<(access::Actor, String), Failure> {
    if admin_only
        && !members
            .is_admin(request.user.try_into().map_err(|_| Failure::Invalid)?)
            .await?
    {
        return Err(Failure::Forbidden);
    }
    let value = hex::encode(OsRng.r#gen::<[u8; 32]>());
    let actor = identity
        .issue(
            request.user,
            request.revision,
            &Sha256::digest(&value),
            request.replace.as_deref(),
            request.generation,
        )
        .await?;
    Ok((actor, value))
}
