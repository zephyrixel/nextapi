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
    pub platform: Platform,
    pub issuer: Option<String>,
    #[serde(default)]
    pub organizations: Vec<String>,
    #[serde(default)]
    pub organization_fields: Vec<String>,
    pub display_name_field: Option<String>,
    pub authorize_url: String,
    pub token_url: String,
    pub models_url: Option<String>,
    pub quota_url: Option<String>,
    pub personal_account: Option<String>,
    pub resource_url: String,
    pub client_id: String,
    pub client_secret: Option<String>,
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
    pub(crate) config: std::sync::Arc<Config>,
    pub(crate) local: bool,
    callback: String,
    authorize: Url,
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
    signed_subject: Option<String>,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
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

impl Provider {
    pub fn new(config: Config, callback: String, local: bool) -> Result<Self, Error> {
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
        let authorize = endpoint(&config.authorize_url, local)?;
        endpoint(&config.token_url, local)?;
        let resource = endpoint(&config.resource_url, local)?;
        endpoint(&callback, local)?;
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
            if endpoint(url, local)?.origin() != resource.origin() {
                return Err(Error::Invalid);
            }
        }
        if (config.quota_url.is_some() && config.platform != Platform::Openai)
            || config.personal_account.as_ref().is_some_and(|id| {
                config.quota_url.is_none()
                    || id.is_empty()
                    || id.len() > 128
                    || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            || authorize.query().is_some()
            || config
                .models
                .iter()
                .any(|(alias, model)| !model.valid(alias, config.platform))
            || (!config.models.is_empty()
                && !matches!(
                    config.platform,
                    Platform::Openai | Platform::Claude | Platform::Gemini
                ))
            || config.anthropic_beta.as_deref().is_some_and(|s| {
                config.platform != Platform::Claude
                    || s.parse::<reqwest::header::HeaderValue>().is_err()
            })
            || config
                .display_name_field
                .as_deref()
                .is_some_and(|s| config.issuer.is_none() || s.is_empty() || s.len() > 64)
            || config.scope.trim().is_empty()
            || config.client_id.trim().is_empty()
            || config
                .client_secret
                .as_ref()
                .is_some_and(|s| s.trim().is_empty())
        {
            return Err(Error::Invalid);
        }
        let client = outbound::client(Duration::from_secs(10)).map_err(|_| Error::Unavailable)?;
        Ok(Self {
            client,
            overrides: Default::default(),
            config: std::sync::Arc::new(config),
            local,
            callback,
            authorize,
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

    pub fn with_client(&self, client: Client) -> Self {
        Self {
            client,
            ..self.clone()
        }
    }
    pub fn upstream(&self) -> Option<&'static str> {
        match self.config.platform {
            Platform::Openai => Some("openai"),
            Platform::Claude => Some("claude"),
            Platform::Gemini => Some("gemini"),
            _ => None,
        }
    }
    pub fn registration(&self) -> bool {
        self.config.allow_registration && self.upstream().is_none()
    }

    // Scope persisted subjects and sealed material to this issuer and application.
    pub fn namespace(&self) -> String {
        let c = &self.config;
        if let Some(issuer) = &c.issuer {
            return URL_SAFE_NO_PAD
                .encode(Sha256::digest(format!("oidc\n{issuer}\n{}", c.client_id)));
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
        if self.config.platform == Platform::Gemini {
            q.append_pair("access_type", "offline")
                .append_pair("prompt", "consent")
                .append_pair("include_granted_scopes", "true");
        }
        drop(q);
        url
    }

    pub async fn exchange(&self, code: &str, state: &str, verifier: &str) -> Result<Tokens, Error> {
        if code.trim().is_empty() || code.len() > 4096 {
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
                refresh_token: t.refresh_token,
                expires_at,
            },
            t.id_token,
        ))
    }

    pub(crate) fn resource(&self, tokens: &Tokens) -> RequestBuilder {
        self.client
            .get(self.resource.clone())
            .bearer_auth(&tokens.access_token)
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
        let req = self.headers(self.resource(tokens));
        let json = read(req).await?;
        if !json.is_object() || json.get("error").is_some() {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    pub(crate) fn headers(&self, mut req: RequestBuilder) -> RequestBuilder {
        if let Some(id) = &self.config.personal_account {
            req = req.header("chatgpt-account-id", id);
        }
        if self.config.platform == Platform::Claude {
            req = req.header("anthropic-version", "2023-06-01");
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
