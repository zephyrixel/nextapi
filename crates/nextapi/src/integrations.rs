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
    compliance_notice: Option<String>,
    trusted_proxy: Option<std::net::IpAddr>,
    #[serde(default)]
    exempt_admin_control: bool,
    sealing_key: String,
    email: Option<crate::mail::Config>,
    #[serde(default)]
    oauth: BTreeMap<String, oauth::Config>,
    #[serde(default)]
    payments: Vec<payments::Config>,
}

pub struct Integrations {
    pub origin: String,
    pub compliance_notice: Option<String>,
    pub trusted_proxy: Option<std::net::IpAddr>,
    pub exempt_admin_control: bool,
    pub oauth: BTreeMap<String, Provider>,
    pub email: Option<crate::mail::Mailer>,
    pub rails: Vec<payments::Rail>,
    seal: LessSafeKey,
}

impl Integrations {
    pub fn load() -> Result<Self, &'static str> {
        let path =
            std::env::var_os("NEXTAPI_INTEGRATIONS").ok_or("integration configuration missing")?;
        let data = fs::read(path).map_err(|_| "integration configuration unreadable")?;
        let file: File =
            serde_json::from_slice(&data).map_err(|_| "invalid integration configuration")?;
        if file
            .compliance_notice
            .as_ref()
            .is_some_and(|n| n.trim().is_empty() || n.len() > 16384)
        {
            return Err("invalid compliance notice");
        }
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
        let mut routes = std::collections::BTreeSet::new();
        for (name, config) in file.oauth {
            if !(1..=40).contains(&name.len())
                || !name
                    .bytes()
                    .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'-' | b'_'))
            {
                return Err("invalid provider name");
            }
            let callback = if config.callback_alias {
                format!("{}/api/v2/auth/callback/{name}", file.origin)
            } else {
                format!("{}/api/v2/oauth/{name}/callback", file.origin)
            };
            let provider = Provider::new(config, callback, local)
                .map_err(|_| "invalid authorization provider")?;
            for alias in provider.models().keys() {
                if !routes.insert((provider.upstream(), alias.clone())) {
                    return Err("ambiguous inference model");
                }
            }
            oauth.insert(name, provider);
        }
        let mut rails = Vec::new();
        let mut revisions = std::collections::BTreeSet::new();
        let mut active = BTreeMap::new();
        for item in file.payments {
            let rail = payments::Rail::new(item, &file.origin, local)
                .map_err(|_| "invalid payment configuration")?;
            if !revisions.insert((rail.method, rail.instance.revision))
                || (rail.instance.accepts_new
                    && active
                        .insert(
                            (rail.method, rail.product.id.clone()),
                            rail.product_revision.clone(),
                        )
                        .is_some_and(|old| old != rail.product_revision))
            {
                return Err("ambiguous payment configuration");
            }
            rails.push(rail);
        }
        Ok(Self {
            email: file
                .email
                .map(|c| crate::mail::Mailer::new(c, local))
                .transpose()?,
            origin: file.origin,
            compliance_notice: file.compliance_notice,
            trusted_proxy: file.trusted_proxy.map(|ip| ip.to_canonical()),
            exempt_admin_control: file.exempt_admin_control,
            oauth,
            seal,
            rails,
        })
    }
    pub async fn credentials(
        &self,
        store: &storage::PgStore,
        plan: &gateway::chat::Plan,
        account: core_types::AccountId,
        provider: &str,
    ) -> Result<(&Provider, oauth::Tokens), oauth::Error> {
        let client = self.oauth.get(provider).ok_or(oauth::Error::Unavailable)?;
        let generation = plan.authorization(account).ok_or(oauth::Error::Denied)?;
        let sealed = store
            .inference_material(account.get(), plan, generation, provider)
            .await
            .map_err(|_| oauth::Error::Unavailable)?;
        let tokens = self.tokens(account.get(), client, sealed)?;
        if tokens.expires_at.is_none_or(|at| at <= chrono::Utc::now()) {
            return Err(oauth::Error::Denied);
        }
        Ok((client, tokens))
    }

    pub fn tokens(
        &self,
        account: i64,
        provider: &Provider,
        mut sealed: Vec<u8>,
    ) -> Result<oauth::Tokens, oauth::Error> {
        let context = format!("{account}/{}", provider.namespace());
        serde_json::from_slice(self.open(context.as_bytes(), &mut sealed)?)
            .map_err(|_| oauth::Error::Invalid)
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
