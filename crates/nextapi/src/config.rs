use std::{env, net::SocketAddr};

pub(crate) mod email;
mod integration;
mod publication;

pub struct Config {
    pub deployment: Deployment,
    pub listen: SocketAddr,
    pub database: String,
    pub redis: String,
}

pub enum Deployment {
    Integration(Box<integration::Integration>),
    #[cfg(feature = "fixtures")]
    Fixtures(Option<SocketAddr>),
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
        let deployment = match env::var("NEXTAPI_MODE").as_deref() {
            #[cfg(feature = "fixtures")]
            Ok("simulation") => Deployment::Fixtures(
                env::var("NEXTAPI_MODEL")
                    .ok()
                    .as_deref()
                    .map(local)
                    .transpose()?,
            ),
            Ok("integration") => {
                if env::var_os("NEXTAPI_MODEL").is_some() {
                    return Err("integration targets belong in the integration configuration");
                }
                Deployment::Integration(Box::new(integration::load()?))
            }
            _ => return Err("expected integration mode"),
        };
        Ok(Self {
            deployment,
            listen: local(&env::var("NEXTAPI_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".into()))?,
            database: env::var("NEXTAPI_DATABASE").map_err(|_| "database missing")?,
            redis: env::var("NEXTAPI_REDIS").map_err(|_| "wait service missing")?,
        })
    }
}
