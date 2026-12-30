use std::{env, net::SocketAddr};

pub struct Config {
    pub integrations: Option<crate::integrations::Integrations>,
    pub listen: SocketAddr,
    pub model: Option<SocketAddr>,
    pub database: String,
    pub redis: String,
}

fn local(value: &str) -> Result<SocketAddr, &'static str> {
    value
        .parse::<SocketAddr>()
        .ok()
        .filter(|s| s.ip().is_loopback() && s.port() != 0)
        .ok_or("expected a loopback address and port")
}

impl Config {
    pub fn load() -> Result<Self, &'static str> {
        let integrations = match env::var("NEXTAPI_MODE").as_deref() {
            Ok("simulation") => None,
            Ok("integration") => Some(crate::integrations::Integrations::load()?),
            _ => return Err("expected simulation or integration mode"),
        };
        Ok(Self {
            integrations,
            listen: local(&env::var("NEXTAPI_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".into()))?,
            model: env::var("NEXTAPI_MODEL")
                .ok()
                .as_deref()
                .map(local)
                .transpose()?,
            database: env::var("NEXTAPI_DATABASE").map_err(|_| "database missing")?,
            redis: env::var("NEXTAPI_REDIS").map_err(|_| "wait service missing")?,
        })
    }
}
