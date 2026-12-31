//! Only the grant determines the origin. Paths and legal modes belong to the platform.
use crate::oauth::{Config, Error, Platform, Provider, Tokens};
use chrono::{DateTime, Utc};
use serde::Deserialize;

#[derive(Clone, Copy, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Payg,
    Coding,
    Go,
    Zen,
    Legacy,
    Credits,
}

impl Platform {
    pub(crate) fn upstream(self) -> Option<&'static str> {
        match self {
            Self::Openai => Some("openai"),
            Self::Claude => Some("claude"),
            Self::Gemini => Some("gemini"),
            Self::Antigravity => Some("antigravity"),
            Self::Grok => Some("grok"),
            Self::Kimi => Some("kimi"),
            Self::Zhipu => Some("zhipu"),
            Self::Deepseek => Some("deepseek"),
            Self::Minimax => Some("minimax"),
            Self::OpencodeGo => Some("opencode_go"),
            Self::OllamaCloud => Some("ollama_cloud"),
            Self::Typesafe => Some("typesafe"),
            Self::CommandCode => Some("command_code"),
            Self::Cline => Some("cline"),
            Self::Bedrock => Some("bedrock"),
            _ => None,
        }
    }
}

impl Config {
    pub(crate) fn validate_profile(&self) -> Result<(), Error> {
        use Platform::*;
        let valid = match self.platform {
            Kimi | Zhipu | Minimax => {
                self.direct && matches!(self.mode, Some(Mode::Payg | Mode::Coding))
            }
            Typesafe | CommandCode | Cline => self.direct && self.mode.is_none(),
            Deepseek => self.direct && matches!(self.mode, None | Some(Mode::Payg)),
            OpencodeGo => self.direct && matches!(self.mode, Some(Mode::Go | Mode::Zen)),
            OllamaCloud => self.direct && matches!(self.mode, Some(Mode::Legacy | Mode::Credits)),
            Bedrock => self.direct && self.mode.is_none() && self.region.is_some(),
            Antigravity => !self.direct && self.mode.is_none() && self.project.is_some(),
            _ => self.mode.is_none() && (!self.direct || self.platform.upstream().is_some()),
        };
        if !valid
            || (self.direct
                && (!self.authorize_url.is_empty()
                    || !self.token_url.is_empty()
                    || self.client_secret.is_some()
                    || !self.client_id.is_empty()
                    || !self.scope.is_empty()
                    || self.allow_registration
                    || self.callback_alias))
            || self.region.is_some() && self.platform != Bedrock
            || self.project.is_some() && self.platform != Antigravity
            || [&self.region, &self.project]
                .into_iter()
                .flatten()
                .any(|s| {
                    s.is_empty()
                        || s.len() > 128
                        || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    pub(crate) fn path(&self, action: &str) -> String {
        use Platform::*;
        let prefix = match (self.platform, self.mode, action) {
            (Kimi, Some(Mode::Coding), _) => "/coding/v1",
            (Zhipu, _, "messages") => "/api/anthropic/v1",
            (Zhipu, Some(Mode::Coding), _) => "/api/coding/paas/v4",
            (Zhipu, _, _) => "/api/paas/v4",
            (Kimi | Deepseek | Minimax, _, "messages") => "/anthropic/v1",
            (Deepseek, _, _) => "",
            (CommandCode, _, "messages") => "/provider",
            (CommandCode, _, _) => "/provider/v1",
            (Cline, _, _) => "/api/v1",
            (OpencodeGo, Some(Mode::Go), _) => "/zen/go/v1",
            (OpencodeGo, _, _) => "/zen/v1",
            _ => "/v1",
        };
        format!("{prefix}/{action}")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectGrant {
    access_token: String,
    expires_at: DateTime<Utc>,
    aws_id: Option<String>,
    aws_session: Option<String>,
}

impl Provider {
    pub fn material(&self, input: DirectGrant) -> Result<Tokens, Error> {
        let aws = self.config.platform == Platform::Bedrock;
        if !self.direct()
            || aws != input.aws_id.is_some()
            || (!aws && input.aws_session.is_some())
            || input.expires_at <= Utc::now() + chrono::Duration::minutes(2)
            || std::iter::once(&input.access_token)
                .chain(input.aws_id.iter())
                .chain(input.aws_session.iter())
                .any(|v| {
                    v.is_empty() || v.len() > 16384 || !v.bytes().all(|b| b.is_ascii_graphic())
                })
            || input
                .aws_id
                .as_ref()
                .is_some_and(|s| !s.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err(Error::Invalid);
        }
        Ok(Tokens {
            signed_subject: None,
            access_token: input.access_token,
            expires_at: Some(input.expires_at),
            refresh_token: None,
            aws_id: input.aws_id,
            aws_session: input.aws_session,
        })
    }
}

pub(crate) async fn reset_seconds(mut response: reqwest::Response) -> Option<u32> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 16384 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let json = serde_json::from_slice::<serde_json::Value>(&bytes).ok();
    let msg = json
        .as_ref()
        .and_then(|v| v["error"]["message"].as_str())
        .or_else(|| std::str::from_utf8(&bytes).ok())?;
    let zone = chrono::FixedOffset::east_opt(8 * 3600)?;
    let now = Utc::now();
    msg.as_bytes()
        .windows(19)
        .filter(|s| s[4] == b'-' && s[10] == b' ')
        .find_map(|s| {
            let reset = chrono::NaiveDateTime::parse_from_str(
                std::str::from_utf8(s).ok()?,
                "%Y-%m-%d %H:%M:%S",
            )
            .ok()?
            .and_local_timezone(zone)
            .single()?;
            let seconds = u32::try_from(reset.timestamp() - now.timestamp()).ok()?;
            (1..=35 * 86400).contains(&seconds).then_some(seconds)
        })
}
