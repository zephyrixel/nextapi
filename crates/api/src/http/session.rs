use access::{Actor, session::ConsolePolicy};
use application::write::Failure;
use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, request::Parts},
};
use sha2::{Digest, Sha256};
use std::{future::Future, pin::Pin, sync::Arc};

use super::{boundary::Heavy, error::Error};

pub fn random_value() -> String {
    use rand::{Rng, rngs::OsRng};
    hex::encode(OsRng.r#gen::<[u8; 32]>())
}

pub fn digest(data: impl AsRef<[u8]>) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Error> {
    let mut found = None;
    for line in headers.get_all("cookie") {
        let line = line.to_str().map_err(|_| Error::Unauthenticated)?;
        for field in line.split(';') {
            let (key, value) = field.split_once('=').unwrap_or((field, ""));
            if key.trim() == name {
                if found.is_some() || value.trim().is_empty() {
                    return Err(Error::Unauthenticated);
                }
                found = Some(value);
            }
        }
    }
    Ok(found)
}

pub fn authenticator_code(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("x-authenticator-code")
        .and_then(|value| value.to_str().ok())
}

pub fn session_digest(headers: &HeaderMap) -> Result<Vec<u8>, Error> {
    cookie(headers, "session")?
        .map(digest)
        .ok_or(Error::Unauthenticated)
}
type Load =
    dyn Fn(Vec<u8>) -> Pin<Box<dyn Future<Output = Result<Actor, Failure>> + Send>> + Send + Sync;
type Throttle = dyn Fn(&'static str, i64, i64) -> Pin<Box<dyn Future<Output = Result<(), Failure>> + Send>>
    + Send
    + Sync;

#[derive(Clone)]
pub struct Session {
    load: Arc<Load>,
    throttle: Arc<Throttle>,
    policy: ConsolePolicy,
}

impl Session {
    pub fn new<L, LF, T, TF>(load: L, throttle: T, policy: ConsolePolicy) -> Self
    where
        L: Fn(Vec<u8>) -> LF + Send + Sync + 'static,
        LF: Future<Output = Result<Actor, Failure>> + Send + 'static,
        T: Fn(&'static str, i64, i64) -> TF + Send + Sync + 'static,
        TF: Future<Output = Result<(), Failure>> + Send + 'static,
    {
        Self {
            load: Arc::new(move |digest| Box::pin(load(digest))),
            throttle: Arc::new(move |category, subject, limit| {
                Box::pin(throttle(category, subject, limit))
            }),
            policy,
        }
    }

    pub(super) async fn still_admin(&self, digest: Vec<u8>, previous: &Actor) -> bool {
        (self.load)(digest).await.is_ok_and(|actor| {
            actor.admin && actor.id == previous.id && actor.revision == previous.revision
        })
    }

    pub async fn user(&self, parts: &axum::http::request::Parts) -> Result<Actor, Error> {
        let actor = (self.load)(session_digest(&parts.headers)?).await?;
        if self.policy.throttle(&actor).map_err(|_| Error::Forbidden)? {
            let (category, limit) = if parts.extensions.get::<Heavy>().is_some() {
                ("heavy", 60)
            } else {
                ("user", 1200)
            };
            (self.throttle)(category, actor.id, limit).await?;
        }
        Ok(actor)
    }

    pub async fn admin(&self, parts: &axum::http::request::Parts) -> Result<Actor, Error> {
        let actor = self.user(parts).await?;
        ConsolePolicy::admin(&actor).map_err(|_| Error::Forbidden)?;
        Ok(actor)
    }
}

pub struct User(pub Actor);
pub struct Admin(pub Actor);

fn session(parts: &Parts) -> Result<Session, Error> {
    parts
        .extensions
        .get::<Session>()
        .cloned()
        .ok_or(Error::Unavailable)
}

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Error> {
        Ok(Self(session(parts)?.user(parts).await?))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Admin {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Error> {
        Ok(Self(session(parts)?.admin(parts).await?))
    }
}

pub fn session_cookie(value: &str, age: u32, origin: &str) -> String {
    let secure = if origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    format!("session={value}; HttpOnly; SameSite=Strict; Path=/api/v2; Max-Age={age}{secure}")
}
