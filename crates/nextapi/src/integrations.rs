//! Process configuration. Secrets never enter control DTOs or database settings.
use base64::{Engine, engine::general_purpose::STANDARD};
use providers::oauth::{self, Provider};
use rand::{Rng, rngs::OsRng};
use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey};
use serde::Deserialize;
use std::{collections::BTreeMap, fs};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    origin: String,
    sealing_key: String,
    #[serde(default)]
    oauth: BTreeMap<String, oauth::Config>,
    #[serde(default)]
    payments: Vec<payments::Config>,
}

pub struct Integrations {
    pub origin: String,
    pub oauth: BTreeMap<String, Provider>,
    pub rails: BTreeMap<&'static str, payments::Rail>,
    seal: LessSafeKey,
}

impl Integrations {
    pub fn load() -> Result<Self, &'static str> {
        let path =
            std::env::var_os("NEXTAPI_INTEGRATIONS").ok_or("integration configuration missing")?;
        let data = fs::read(path).map_err(|_| "integration configuration unreadable")?;
        let file: File =
            serde_json::from_slice(&data).map_err(|_| "invalid integration configuration")?;
        let local = file.origin.starts_with("http://");
        let origin = oauth::endpoint(&file.origin, local).map_err(|_| "invalid public origin")?;
        if origin.origin().ascii_serialization() != file.origin {
            return Err("expected a canonical origin");
        }
        let key = STANDARD
            .decode(file.sealing_key)
            .map_err(|_| "invalid sealing key")?;
        let seal = LessSafeKey::new(
            UnboundKey::new(&aead::AES_256_GCM, &key).map_err(|_| "invalid sealing key")?,
        );
        let mut oauth = BTreeMap::new();
        for (name, config) in file.oauth {
            if !(1..=40).contains(&name.len())
                || !name
                    .bytes()
                    .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'-' | b'_'))
            {
                return Err("invalid provider name");
            }
            let callback = format!("{}/api/v2/oauth/{name}/callback", file.origin);
            let provider = Provider::new(config, callback, local)
                .map_err(|_| "invalid authorization provider")?;
            oauth.insert(name, provider);
        }
        let mut rails = BTreeMap::new();
        for item in file.payments {
            let rail = payments::Rail::new(item, &file.origin, local)
                .map_err(|_| "invalid payment configuration")?;
            if rails.insert(rail.method, rail).is_some() {
                return Err("duplicate payment method");
            }
        }
        Ok(Self {
            origin: file.origin,
            oauth,
            seal,
            rails,
        })
    }
    pub fn seal(&self, context: &[u8], mut data: Vec<u8>) -> Result<Vec<u8>, oauth::Error> {
        let nonce = OsRng.r#gen::<[u8; 12]>();
        self.seal
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(context),
                &mut data,
            )
            .map_err(|_| oauth::Error::Unavailable)?;
        data.extend_from_slice(&nonce);
        Ok(data)
    }
    pub fn open<'a>(&self, context: &[u8], data: &'a mut [u8]) -> Result<&'a [u8], oauth::Error> {
        let (body, nonce) =
            data.split_at_mut(data.len().checked_sub(12).ok_or(oauth::Error::Invalid)?);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| oauth::Error::Invalid)?;
        self.seal
            .open_in_place(nonce, Aad::from(context), body)
            .map(|plain| &*plain)
            .map_err(|_| oauth::Error::Invalid)
    }
}
