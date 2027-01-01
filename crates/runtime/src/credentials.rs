use application::write::Failure;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use rand::rngs::OsRng;

pub fn hash(input: &str) -> Option<String> {
    Argon2::default()
        .hash_password(input.as_bytes(), &SaltString::generate(&mut OsRng))
        .ok()
        .map(|v| v.to_string())
}

fn verify(input: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(input.as_bytes(), &hash)
            .is_ok()
    })
}

pub async fn verify_with_permit(
    permit: tokio::sync::OwnedSemaphorePermit,
    password: String,
    verifier: String,
) -> Result<(), Failure> {
    let verified = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        verify(&password, &verifier)
    })
    .await
    .map_err(|_| Failure::Unavailable)?;
    if verified {
        Ok(())
    } else {
        Err(Failure::Authentication)
    }
}

pub async fn password_hash(
    budget: std::sync::Arc<tokio::sync::Semaphore>,
    password: String,
    previous: Option<(String, String)>,
) -> Result<String, Failure> {
    if !access::session::valid_new_password(&password) {
        return Err(Failure::Invalid);
    }
    let permit = budget.try_acquire_owned().map_err(|_| Failure::Rate)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if let Some((current, stored)) = previous
            && (!access::session::valid_presented_password(&current) || !verify(&current, &stored))
        {
            return Err(Failure::Authentication);
        }
        hash(&password).ok_or(Failure::Unavailable)
    })
    .await
    .map_err(|_| Failure::Unavailable)?
}
