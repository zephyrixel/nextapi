use application::installation::Installation;
use serde::Deserialize;
use std::io::Read;

pub fn preflight(state: Installation) -> &'static str {
    match state {
        Installation::Empty => "empty",
        Installation::NeedsInit => "init required",
        Installation::Ready => "initialized",
        Installation::Incompatible => "incompatible schema",
    }
}

pub fn initialization(installed: bool) {
    println!(
        "{}",
        if installed {
            "initialized"
        } else {
            "already initialized"
        }
    );
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallUser {
    #[serde(rename = "terms_revision")]
    _terms_revision: Option<String>,
    name: String,
    password: String,
}

fn users(reader: impl Read) -> Result<Vec<InstallUser>, &'static str> {
    const LIMIT: u64 = 32 * 1024;
    const INPUT: &str = "expected local users on stdin";
    // Reject a valid JSON prefix followed by excess input, including whitespace.
    let mut bytes = Vec::new();
    reader
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INPUT)?;
    if bytes.len() > LIMIT as usize {
        return Err(INPUT);
    }
    serde_json::from_slice(&bytes).map_err(|_| INPUT)
}

pub fn local_users(
    hash: fn(&str) -> Option<String>,
) -> Result<Vec<(String, String)>, &'static str> {
    users(std::io::stdin().lock())?
        .into_iter()
        .map(|user| {
            if !access::registration::valid_local_name(&user.name)
                || !access::session::valid_new_password(&user.password)
            {
                return Err("invalid local user");
            }
            let verifier = hash(&user.password).ok_or("hashing failed")?;
            Ok((user.name, verifier))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installation_limit_includes_trailing_input() {
        let mut input = b"[]".to_vec();
        input.resize(32 * 1024, b' ');
        assert!(users(input.as_slice()).is_ok());
        input.push(b' ');
        assert!(users(input.as_slice()).is_err());
    }
}
