//! Authorization code clients. Only the operator supplies endpoint URLs.
//! No redirects, cookies, fallback proxies, raw provider errors or automatic retries.
#[path = "social.rs"]
mod social;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use url::Url;

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Openai,
    Claude,
    Gemini,
    Antigravity,
    Grok,
    Kimi,
    Zhipu,
    Deepseek,
    Minimax,
    OpencodeGo,
    OllamaCloud,
    Typesafe,
    CommandCode,
    Cline,
    Bedrock,
    Github,
    Google,
    Linuxdo,
    Userinfo,
    Oidc,
    WechatOpen,
    WechatOfficial,
    WechatMobile,
    Dingtalk,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub adaptation: Option<crate::adaptation::Settings>,
    pub platform: Platform,
    pub issuer: Option<String>,
    #[serde(default)]
    pub organizations: Vec<String>,
    #[serde(default)]
    pub organization_fields: Vec<String>,
    pub display_name_field: Option<String>,
    #[serde(default)]
    pub direct: bool,
    pub mode: Option<crate::profile::Mode>,
    pub region: Option<String>,
    pub project: Option<String>,
    pub api_url: Option<String>,
    #[serde(default)]
    pub authorize_url: String,
    #[serde(default)]
    pub token_url: String,
    pub models_url: Option<String>,
    pub quota_url: Option<String>,
    pub search: Option<crate::action::Connector>,
    pub personal_account: Option<String>,
    pub resource_url: String,
    #[serde(default)]
    pub artifact_origins: Vec<String>,
    pub vertex: Option<crate::batch::Vertex>,
    #[serde(default)]
    pub client_id: String,
    pub client_secret: Option<String>,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub allow_registration: bool,
    #[serde(default)]
    pub callback_alias: bool,
    pub anthropic_beta: Option<String>,
    #[serde(default)]
    pub models: std::collections::BTreeMap<String, crate::connector::Model>,
}

#[derive(Clone)]
pub struct Provider {
    overrides: reqwest::header::HeaderMap,
    pub(crate) client: Client,
    pub(crate) inference: Client,
    pub(crate) config: std::sync::Arc<Config>,
    pub(crate) local: bool,
    callback: String,
    authorize: Url,
    pub(crate) api: Url,
    pub(crate) resource: Url,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Revoked,
    Unavailable,
    Limited,
    Denied,
}

#[derive(Serialize, Deserialize)]
pub struct Tokens {
    #[serde(skip)]
    pub(crate) signed_subject: Option<String>,
    pub access_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) aws_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) aws_session: Option<String>,
    pub refresh_token: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
}

impl Tokens {
    pub fn valid_at(&self, now: DateTime<Utc>) -> bool {
        self.expires_at.is_some_and(|expiry| expiry > now)
    }

    /// Imported authorizations must already be usable when the batch is accepted.
    pub fn import_expiry(&self, now: DateTime<Utc>) -> Result<DateTime<Utc>, Error> {
        self.expires_at
            .filter(|expires| *expires > now && !self.access_token.trim().is_empty())
            .ok_or(Error::Invalid)
    }
}

#[derive(Deserialize)]
struct Exchange {
    id_token: Option<String>,
    access_token: String,
    refresh_token: Option<String>,
    token_type: Option<String>,
    expires_in: Option<i64>,
}

pub fn endpoint(value: &str, local: bool) -> Result<Url, Error> {
    outbound::endpoint(value, local).ok_or(Error::Invalid)
}

fn inference_client(
    config: &Config,
    client: &Client,
    profiles: &crate::adaptation::Clients,
) -> Result<Client, Error> {
    match config
        .adaptation
        .as_ref()
        .and_then(|p| p.tls_profile.as_ref())
    {
        Some(name) => profiles.get(name).cloned().ok_or(Error::Invalid),
        None => Ok(client.clone()),
    }
}

pub fn configure(
    configs: std::collections::BTreeMap<String, Config>,
    origin: &str,
    local: bool,
    limits: &crate::adaptation::Limits,
    profiles: &crate::adaptation::Clients,
    callback_url: fn(&str, &str, bool) -> String,
) -> Result<std::collections::BTreeMap<String, Provider>, &'static str> {
    let mut oauth = std::collections::BTreeMap::new();
    for (name, config) in configs {
        if !(1..=40).contains(&name.len())
            || !name
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'-' | b'_'))
        {
            return Err("invalid provider name");
        }
        let callback = callback_url(origin, &name, config.callback_alias);
        let provider = Provider::configured(config, callback, local, limits, profiles)
            .map_err(|_| "invalid authorization provider")?;
        oauth.insert(name, provider);
    }
    if !crate::models::Directory::new(&oauth).unique_aliases() {
        return Err("ambiguous inference model");
    }
    Ok(oauth)
}

impl Provider {
    pub fn new(config: Config, callback: String, local: bool) -> Result<Self, Error> {
        Self::configured(
            config,
            callback,
            local,
            &Default::default(),
            &Default::default(),
        )
    }

    fn configured(
        mut config: Config,
        callback: String,
        local: bool,
        limits: &crate::adaptation::Limits,
        profiles: &crate::adaptation::Clients,
    ) -> Result<Self, Error> {
        crate::adaptation::compile(&mut config, limits)?;
        if config.platform == Platform::Dingtalk
            && (config.organizations.is_empty()
                || config
                    .organizations
                    .iter()
                    .any(|id| id.trim().is_empty() || id.len() > 128)
                || config.organization_fields.iter().any(|key| {
                    !matches!(
                        key.as_str(),
                        "deptIdList" | "title" | "orgEmail" | "jobNumber" | "department" | "nick"
                    )
                }))
        {
            return Err(Error::Invalid);
        }
        if (config.platform.wechat() || config.platform == Platform::Dingtalk)
            && config.client_secret.is_none()
        {
            return Err(Error::Invalid);
        }
        let resource = endpoint(&config.resource_url, local)?;
        let api = match &config.api_url {
            Some(url) => {
                let api = endpoint(url, local)?;
                if api.path() != "/"
                    || api.query().is_some()
                    || config.platform.upstream().is_none()
                {
                    return Err(Error::Invalid);
                }
                api
            }
            None => resource.clone(),
        };
        config.validate_profile()?;
        if config.platform == Platform::OpencodeGo {
            for model in config.models.values_mut() {
                model.opencode(config.mode == Some(crate::profile::Mode::Zen));
            }
        }
        if let Some(connector) = &config.search {
            endpoint(&connector.url, local)?;
            if config.platform.upstream().is_none()
                || connector.groups.is_empty()
                || connector.groups.iter().any(|g| *g <= 0)
                || connector.quota == 0
                || connector.authorization.trim().is_empty()
                || connector
                    .authorization
                    .parse::<reqwest::header::HeaderValue>()
                    .is_err()
            {
                return Err(Error::Invalid);
            }
        }
        let authorize = if config.direct {
            resource.clone()
        } else {
            endpoint(&config.token_url, local)?;
            endpoint(&config.authorize_url, local)?
        };
        outbound::browser_url(&callback, local).ok_or(Error::Invalid)?;
        match (&config.issuer, config.platform) {
            (Some(issuer), Platform::Oidc)
                if endpoint(issuer, local)?.query().is_none()
                    && config.scope.split_ascii_whitespace().any(|s| s == "openid") => {}
            (Some(_), _) | (None, Platform::Oidc) => return Err(Error::Invalid),
            _ => {}
        }
        for url in [&config.models_url, &config.quota_url]
            .into_iter()
            .flatten()
        {
            if ![resource.origin(), api.origin()].contains(&endpoint(url, local)?.origin()) {
                return Err(Error::Invalid);
            }
        }
        if config
            .vertex
            .as_ref()
            .is_some_and(|v| !v.valid() || config.platform != Platform::Gemini)
            || config.artifact_origins.iter().any(|s| {
                outbound::endpoint(s, local).is_none_or(|u| u.path() != "/" || u.query().is_some())
            })
            || (config.quota_url.is_some()
                && !matches!(
                    config.platform,
                    Platform::Openai
                        | Platform::Grok
                        | Platform::Deepseek
                        | Platform::Kimi
                        | Platform::Zhipu
                        | Platform::Minimax
                        | Platform::OllamaCloud
                        | Platform::OpencodeGo
                ))
            || config.personal_account.as_ref().is_some_and(|id| {
                config.platform != Platform::Openai
                    || config.quota_url.is_none()
                    || id.is_empty()
                    || id.len() > 128
                    || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            || (!config.direct && authorize.query().is_some())
            || config
                .models
                .iter()
                .any(|(alias, model)| !model.valid(alias, config.platform))
            || (!config.models.is_empty() && config.platform.upstream().is_none())
            || config.anthropic_beta.as_deref().is_some_and(|s| {
                config.platform != Platform::Claude
                    || s.parse::<reqwest::header::HeaderValue>().is_err()
            })
            || config
                .display_name_field
                .as_deref()
                .is_some_and(|s| config.issuer.is_none() || s.is_empty() || s.len() > 64)
            || (!config.direct
                && (config.scope.trim().is_empty() || config.client_id.trim().is_empty()))
            || config
                .client_secret
                .as_ref()
                .is_some_and(|s| s.trim().is_empty())
        {
            return Err(Error::Invalid);
        }
        let client = outbound::client(Duration::from_secs(10)).map_err(|_| Error::Unavailable)?;
        let inference = inference_client(&config, &client, profiles)?;
        Ok(Self {
            inference,
            client,
            overrides: Default::default(),
            config: std::sync::Arc::new(config),
            local,
            callback,
            authorize,
            api,
            resource,
        })
    }
    pub fn with_overrides(
        mut self,
        values: &serde_json::Value,
        account: i64,
        call: i64,
    ) -> Result<Self, Error> {
        self.overrides = override_headers(values, account, call)?;
        Ok(self)
    }

    pub fn with_egress(
        &self,
        client: Client,
        profiles: &crate::adaptation::Clients,
    ) -> Result<Self, Error> {
        let inference = inference_client(&self.config, &client, profiles)?;
        Ok(Self {
            client,
            inference,
            ..self.clone()
        })
    }
    pub fn upstream(&self) -> Option<&'static str> {
        self.config.platform.upstream()
    }
    pub fn direct(&self) -> bool {
        self.config.direct
    }
    pub fn registration(&self) -> bool {
        self.config.allow_registration && self.upstream().is_none()
    }

    // Scope persisted subjects and sealed material to this issuer and application.
    pub fn setup_only(&self) -> bool {
        self.config.platform == Platform::Claude && self.config.scope == "user:inference"
    }

    pub fn namespace(&self) -> String {
        // Do not accept a setup callback or decrypt a setup binding under
        // broader permissions after a configuration change.
        if self.setup_only() {
            let c = &self.config;
            return URL_SAFE_NO_PAD.encode(Sha256::digest(format!(
                "setup\n{}\n{}\n{}\n{}\n{:?}",
                c.authorize_url, c.token_url, c.resource_url, c.client_id, c.api_url
            )));
        }
        let c = &self.config;
        if let Some(issuer) = &c.issuer {
            return URL_SAFE_NO_PAD
                .encode(Sha256::digest(format!("oidc\n{issuer}\n{}", c.client_id)));
        }
        if c.direct
            || c.api_url.is_some()
            || c.project.is_some()
            || c.mode.is_some()
            || c.region.is_some()
        {
            return URL_SAFE_NO_PAD.encode(Sha256::digest(format!(
                "{:?}",
                (
                    c.platform.upstream(),
                    c.direct,
                    c.mode,
                    &c.authorize_url,
                    &c.token_url,
                    &c.resource_url,
                    &c.api_url,
                    &c.client_id,
                    &c.region,
                    &c.project,
                    &c.personal_account
                )
            )));
        }
        if let Some(channel) = c.platform.channel() {
            return URL_SAFE_NO_PAD.encode(Sha256::digest(format!(
                "{channel}\n{}\n{}\n{}\n{}",
                c.authorize_url, c.token_url, c.resource_url, c.client_id
            )));
        }
        let suffix = c
            .personal_account
            .as_ref()
            .map(|id| format!("\npersonal/{id}"))
            .unwrap_or_default();
        URL_SAFE_NO_PAD.encode(Sha256::digest(format!(
            "{}\n{}\n{}\n{}{suffix}",
            c.authorize_url, c.token_url, c.resource_url, c.client_id
        )))
    }

    pub fn callback(&self) -> &str {
        &self.callback
    }

    pub fn authorize(&self, state: &str, verifier: &str) -> Url {
        let mut url = self.authorize.clone();
        let mut q = url.query_pairs_mut();
        if self.config.platform.wechat() {
            q.append_pair("appid", &self.config.client_id)
                .append_pair("redirect_uri", &self.callback)
                .append_pair("response_type", "code")
                .append_pair("scope", &self.config.scope)
                .append_pair("state", state);
            drop(q);
            url.set_fragment(Some("wechat_redirect"));
            return url;
        }
        q.append_pair("client_id", &self.config.client_id)
            .append_pair("redirect_uri", &self.callback)
            .append_pair("response_type", "code")
            .append_pair("scope", &self.config.scope)
            .append_pair("state", state)
            .append_pair("code_challenge_method", "S256")
            .append_pair(
                "code_challenge",
                &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)),
            );
        if self.config.issuer.is_some() {
            q.append_pair("nonce", &crate::oidc::nonce(verifier));
        }
        if matches!(
            self.config.platform,
            Platform::Gemini | Platform::Antigravity
        ) {
            q.append_pair("access_type", "offline")
                .append_pair("prompt", "consent")
                .append_pair("include_granted_scopes", "true");
        }
        drop(q);
        url
    }

    pub async fn exchange(&self, code: &str, state: &str, verifier: &str) -> Result<Tokens, Error> {
        if self.direct() || code.trim().is_empty() || code.len() > 4096 {
            return Err(Error::Invalid);
        }
        let mut fields = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.callback),
            ("code_verifier", verifier),
        ];
        if self.config.platform == Platform::Claude {
            fields.push(("state", state));
        }
        let discovery = self.discover().await?;
        let (mut tokens, id_token) = self.tokens(fields).await?;
        if let Some(keys) = discovery {
            tokens.signed_subject = Some(
                self.verify_identity(
                    &keys,
                    id_token.as_deref().ok_or(Error::Denied)?,
                    verifier,
                    &tokens.access_token,
                )
                .await?,
            );
        }
        if self.config.personal_account.is_some() {
            self.quota(&tokens).await?;
        }
        Ok(tokens)
    }
    pub async fn refresh(&self, previous: &Tokens) -> Result<Tokens, Error> {
        let value = previous.refresh_token.as_deref().ok_or(Error::Revoked)?;
        let (mut next, _) = self
            .tokens(vec![
                ("grant_type", "refresh_token"),
                ("refresh_token", value),
            ])
            .await?;
        if next.refresh_token.is_none() {
            next.refresh_token = previous.refresh_token.clone();
        }
        Ok(next)
    }
    async fn tokens<'a>(
        &'a self,
        mut fields: Vec<(&'static str, &'a str)>,
    ) -> Result<(Tokens, Option<String>), Error> {
        fields.push(("client_id", &self.config.client_id));
        if let Some(secret) = &self.config.client_secret {
            fields.push(("client_secret", secret))
        }
        let request = self
            .client
            .post(&self.config.token_url)
            .header("accept", "application/json");
        let request = if self.config.platform == Platform::Claude {
            request.json(
                &fields
                    .into_iter()
                    .collect::<std::collections::BTreeMap<_, _>>(),
            )
        } else {
            request.form(&fields)
        };
        let json = read(request).await?;
        if json.get("error").is_some() {
            return Err(if json["error"] == "invalid_grant" {
                Error::Revoked
            } else {
                Error::Denied
            });
        }
        if self.setup_only()
            && json
                .get("scope")
                .is_some_and(|scope| scope != "user:inference")
        {
            return Err(Error::Denied);
        }
        let t: Exchange = serde_json::from_value(json).map_err(|_| Error::Invalid)?;
        if t.access_token.trim().is_empty()
            || t.token_type
                .is_some_and(|s| !s.eq_ignore_ascii_case("bearer"))
            || t.refresh_token
                .as_ref()
                .is_some_and(|s| s.trim().is_empty())
        {
            return Err(Error::Invalid);
        }
        let expires_at = match t.expires_in {
            Some(seconds @ 1..=315360000) => Some(Utc::now() + chrono::Duration::seconds(seconds)),
            None if self.upstream().is_none() => None,
            _ => return Err(Error::Invalid),
        };
        Ok((
            Tokens {
                signed_subject: None,
                access_token: t.access_token,
                aws_id: None,
                aws_session: None,
                refresh_token: t.refresh_token,
                expires_at,
            },
            t.id_token,
        ))
    }

    pub(crate) fn resource(&self, tokens: &Tokens) -> RequestBuilder {
        self.authorized(self.client.get(self.resource.clone()), tokens)
            .header("accept", "application/json")
    }
    pub async fn subject(&self, tokens: &Tokens) -> Result<(String, Option<String>), Error> {
        if self.upstream().is_some() {
            return Err(Error::Denied);
        }
        let json = read(self.resource(tokens)).await?;
        let id = match self.config.platform {
            Platform::Github | Platform::Linuxdo => json["id"]
                .as_u64()
                .filter(|&n| n > 0)
                .map(|n| n.to_string()),
            _ => json["sub"].as_str().map(String::from),
        };
        if self.config.issuer.is_some()
            && (tokens.signed_subject.is_none() || tokens.signed_subject != id)
        {
            return Err(Error::Denied);
        }
        let subject = id
            .filter(|s| !s.trim().is_empty() && s.len() <= 255 && !s.contains(char::is_control))
            .ok_or(Error::Invalid)?;
        let display = match &self.config.display_name_field {
            Some(key) => Some(
                json[key]
                    .as_str()
                    .filter(|s| {
                        !s.trim().is_empty() && s.len() <= 128 && !s.contains(char::is_control)
                    })
                    .ok_or(Error::Invalid)?
                    .to_owned(),
            ),
            None => None,
        };
        Ok((subject, display))
    }
    pub async fn check(&self, tokens: &Tokens) -> Result<(), Error> {
        if self.upstream().is_none() {
            return Err(Error::Denied);
        }
        let req = if self.config.platform == Platform::Bedrock {
            crate::bedrock::sign(
                self.client.get(self.resource.clone()),
                self.config.region.as_deref().ok_or(Error::Invalid)?,
                tokens,
                &[],
            )?
        } else {
            self.resource(tokens)
        };
        let json = read(req).await?;
        if !json.is_object() || json.get("error").is_some() {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    pub(crate) fn authorized(&self, req: RequestBuilder, tokens: &Tokens) -> RequestBuilder {
        let req = match (self.config.platform, self.direct()) {
            (Platform::Gemini, true) => req.header("x-goog-api-key", &tokens.access_token),
            (Platform::Claude, true) => req.header("x-api-key", &tokens.access_token),
            _ => req.bearer_auth(&tokens.access_token),
        };
        self.headers(req)
    }

    pub(crate) fn headers(&self, mut req: RequestBuilder) -> RequestBuilder {
        if let Some(id) = &self.config.personal_account {
            req = req.header("chatgpt-account-id", id);
        }
        if self.config.platform == Platform::Claude {
            req = req.header("anthropic-version", crate::adaptation::MESSAGES_VERSION);
            if let Some(beta) = &self.config.anthropic_beta {
                req = req.header("anthropic-beta", beta)
            }
        }
        req.headers(self.overrides.clone())
    }
}

// Only these non-routing fields may use server-side substitutions. No client
// headers, environment variables or authorization material are in scope.
pub fn override_headers(
    values: &serde_json::Value,
    account: i64,
    call: i64,
) -> Result<reqwest::header::HeaderMap, Error> {
    use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
    let mut result = HeaderMap::new();
    for (name, template) in values.as_object().ok_or(Error::Invalid)? {
        if !matches!(
            name.as_str(),
            "user-agent" | "accept-language" | "x-client-name" | "x-request-id"
        ) {
            return Err(Error::Invalid);
        }
        let value = template
            .as_str()
            .ok_or(Error::Invalid)?
            .replace("${account_id}", &account.to_string())
            .replace("${call_id}", &call.to_string());
        if value.trim().is_empty()
            || value.len() > 256
            || value.contains(['{', '}', '$'])
            || !value.is_ascii()
        {
            return Err(Error::Invalid);
        }
        result.insert(
            HeaderName::from_bytes(name.as_bytes()).map_err(|_| Error::Invalid)?,
            HeaderValue::from_str(&value).map_err(|_| Error::Invalid)?,
        );
    }
    Ok(result)
}

pub(crate) async fn read(request: RequestBuilder) -> Result<serde_json::Value, Error> {
    let mut response = request.send().await.map_err(|_| Error::Unavailable)?;
    match response.status() {
        StatusCode::UNAUTHORIZED => return Err(Error::Revoked),
        StatusCode::FORBIDDEN => return Err(Error::Denied),
        StatusCode::TOO_MANY_REQUESTS => return Err(Error::Limited),
        StatusCode::BAD_REQUEST => {}
        code if code.is_success() => {}
        _ => return Err(Error::Unavailable),
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Unavailable)? {
        if body.len() + chunk.len() > 512 * 1024 {
            return Err(Error::Invalid);
        }
        body.extend_from_slice(&chunk);
    }
    let json: serde_json::Value = serde_json::from_slice(&body).map_err(|_| Error::Invalid)?;
    if !response.status().is_success() {
        return Err(if json["error"] == "invalid_grant" {
            Error::Revoked
        } else {
            Error::Denied
        });
    }
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_fixture_cannot_select_a_remote_destination() {
        assert!(endpoint("http://127.0.0.1:8080/start", true).is_ok());
        assert!(endpoint("https://example.invalid", true).is_err());
        assert!(endpoint("http://example.invalid", false).is_err());
        assert!(endpoint("https://example.invalid/path#fragment", false).is_err());
    }
}
