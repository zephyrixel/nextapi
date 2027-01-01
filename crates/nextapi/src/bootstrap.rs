use rand::{Rng, rngs::OsRng};
use std::io::Read;
use storage::PgInstallation;

pub async fn initialize(store: &PgInstallation) -> Result<(), &'static str> {
    let mut users = vec![];
    let input: Vec<InstallUser> = serde_json::from_reader(std::io::stdin().lock().take(32 * 1024))
        .map_err(|_| "expected local users on stdin")?;
    for login in input {
        if login.name.trim().is_empty()
            || login.name.len() > 96
            || !access::session::valid_new_password(&login.password)
        {
            return Err("invalid local user");
        }
        let verifier = runtime::credentials::hash(&login.password).ok_or("hashing failed")?;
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallUser {
    #[serde(rename = "terms_revision")]
    _terms_revision: Option<String>,
    name: String,
    password: String,
}
