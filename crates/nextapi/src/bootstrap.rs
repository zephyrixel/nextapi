use crate::http::dto::SessionRequest;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use rand::{Rng, rngs::OsRng};
use std::io::Read;
use storage::PgIdentity;

pub async fn initialize(store: &PgIdentity) -> Result<(), &'static str> {
    let mut users = vec![];
    let input: Vec<SessionRequest> =
        serde_json::from_reader(std::io::stdin().lock().take(32 * 1024))
            .map_err(|_| "expected local users on stdin")?;
    for login in input {
        if login.name.trim().is_empty()
            || login.name.len() > 96
            || !(12..=256).contains(&login.password.len())
        {
            return Err("invalid local user");
        }
        let verifier = hash(&login.password).ok_or("hashing failed")?;
        users.push((login.name, verifier));
    }
    let installed = store
        .initialize(&users, &OsRng.r#gen::<[u8; 32]>())
        .await
        .map_err(|_| "initialization failed")?;
    println!(
        "{}",
        if installed {
            "initialized"
        } else {
            "already initialized"
        }
    );
    Ok(())
}

pub fn hash(input: &str) -> Option<String> {
    Argon2::default()
        .hash_password(input.as_bytes(), &SaltString::generate(&mut OsRng))
        .ok()
        .map(|v| v.to_string())
}

pub fn verify(input: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(input.as_bytes(), &hash)
            .is_ok()
    })
}
