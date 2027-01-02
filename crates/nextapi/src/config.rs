use std::{env, net::SocketAddr};

pub struct Config {
    pub integrations: Option<crate::integrations::Integrations>,
    pub listen: SocketAddr,
    #[cfg(feature = "fixtures")]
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
            #[cfg(feature = "fixtures")]
            Ok("simulation") => None,
            Ok("integration") => Some(crate::integrations::Integrations::load()?),
            _ => return Err("expected integration mode"),
        };
        if integrations.is_some() && env::var_os("NEXTAPI_MODEL").is_some() {
            return Err("integration targets belong in the integration configuration");
        }
        Ok(Self {
            integrations,
            listen: local(&env::var("NEXTAPI_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".into()))?,
            #[cfg(feature = "fixtures")]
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

pub(crate) mod email;
pub(crate) mod integration_options;
pub(crate) mod publication;
