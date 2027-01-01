use crate::sealing::{self, Sealer};
use access::Actor;
use application::{
    factors::{Authenticator, Factor, Sensitive},
    write::Failure,
};
use std::sync::Arc;
use storage::{PgFactors, PgIdentity, RedisWaitRoom};
use totp_rs::{Algorithm, Secret, TOTP};

#[derive(Clone)]
pub struct Verification {
    pub factors: PgFactors,
    pub sealing: Option<Arc<Sealer>>,
    pub waiting: Arc<RedisWaitRoom>,
}

impl Authenticator for Verification {
    async fn enabled(&self, user: i64) -> Result<bool, Failure> {
        Ok(self.factors.enabled(user).await?)
    }

    async fn enroll(&self, actor: &Actor) -> Result<String, Failure> {
        let seed = Secret::generate_secret();
        let sealed = self
            .sealing
            .as_ref()
            .ok_or(Failure::Denied)?
            .seal(
                format!("totp/{}", actor.id).as_bytes(),
                seed.to_bytes().map_err(|_| Failure::Unavailable)?,
            )
            .map_err(seal_failure)?;
        self.factors
            .enroll(actor.id, actor.password_generation, sealed)
            .await?;
        Ok(seed.to_encoded().to_string())
    }

    async fn configure(&self, user: i64, code: &str, enable: bool) -> Result<(), Failure> {
        let factor = self
            .factors
            .factor(Some(user), None, enable)
            .await?
            .ok_or(Failure::Denied)?;
        self.consume(factor, code, None, !enable).await?;
        Ok(())
    }
}

impl Sensitive for Verification {
    async fn sensitive(&self, user: i64, code: Option<&str>) -> Result<(), Failure> {
        if let Some(factor) = self.factors.factor(Some(user), None, false).await? {
            self.consume(factor, code.ok_or(Failure::Authentication)?, None, false)
                .await?;
        }
        Ok(())
    }
}

impl Verification {
    pub async fn verify(&self, key: Vec<u8>, code: &str) -> Result<(i64, i64, i64), Failure> {
        let factor = self
            .factors
            .factor(None, Some(&key), false)
            .await?
            .ok_or(Failure::Authentication)?;
        self.consume(factor, code, Some(key), false).await
    }

    async fn consume(
        &self,
        mut factor: Factor,
        code: &str,
        flow: Option<Vec<u8>>,
        disable: bool,
    ) -> Result<(i64, i64, i64), Failure> {
        self.waiting
            .throttle_subject("totp", factor.user_id, 6)
            .await?;
        let aad = format!("totp/{}", factor.user_id);
        let secret = self
            .sealing
            .as_ref()
            .ok_or(Failure::Denied)?
            .open(aad.as_bytes(), &mut factor.sealed)
            .map_err(seal_failure)?;
        let totp = TOTP::new(Algorithm::SHA1, 6, 0, 30, secret.to_vec())
            .map_err(|_| Failure::Unavailable)?;
        if code.len() != 6 || !totp.check(code, (factor.step * 30) as u64) {
            return Err(Failure::Authentication);
        }
        Ok(self.factors.consume_factor(factor, flow, disable).await?)
    }
}

fn seal_failure(error: sealing::Error) -> Failure {
    match error {
        sealing::Error::Invalid => Failure::Invalid,
        sealing::Error::Unavailable => Failure::Unavailable,
    }
}

#[derive(Clone)]
pub struct Confirmation {
    pub identity: PgIdentity,
    pub budget: Arc<tokio::sync::Semaphore>,
    pub waiting: Arc<RedisWaitRoom>,
}

pub enum ConfirmationError {
    Rejected(Failure),
    Capacity,
}

impl From<Failure> for ConfirmationError {
    fn from(error: Failure) -> Self {
        Self::Rejected(error)
    }
}

impl Confirmation {
    pub async fn verify(
        &self,
        user: i64,
        name: &str,
        password: String,
    ) -> Result<(), ConfirmationError> {
        self.waiting
            .throttle_subject("reauth", user, 5)
            .await
            .map_err(Failure::from)?;
        let current = self.identity.login(name).await.map_err(Failure::from)?;
        if !access::session::valid_presented_password(&password) {
            return Err(Failure::Invalid.into());
        }
        let permit = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| ConfirmationError::Capacity)?;
        Ok(crate::credentials::verify_with_permit(permit, password, current.verifier).await?)
    }
}
