use super::{
    AdaptationError,
    policy::{Version, token},
};
use reqwest::header::{HeaderMap, HeaderName};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// The sole representation of downstream hints outside the HTTP boundary.
#[derive(Clone, Default)]
pub struct Intent {
    pub(super) version: Option<Version>,
    pub(super) betas: BTreeSet<String>,
    pub(super) session: Option<[u8; 32]>,
    pub(super) socket: bool,
}

impl Intent {
    pub fn read(headers: &HeaderMap, path: &str, socket: bool) -> Result<Self, AdaptationError> {
        use AdaptationError::{Capability, Invalid};
        let mut hop = Vec::new();
        for line in headers.get_all("connection") {
            for value in line.to_str().map_err(|_| Invalid)?.split(',') {
                if hop.len() >= 32 {
                    return Err(Invalid);
                }
                hop.push(HeaderName::from_bytes(value.trim().as_bytes()).map_err(|_| Invalid)?);
            }
        }
        let values = |key: &'static str| {
            let end_to_end = !hop.iter().any(|h| h == key);
            headers.get_all(key).iter().filter(move |_| end_to_end)
        };
        let single = |key| {
            let mut lines = values(key);
            let value = lines.next();
            if lines.next().is_some() {
                return Err(Invalid);
            }
            value.map(|v| v.to_str().map_err(|_| Invalid)).transpose()
        };
        let mut intent = Self {
            socket,
            ..Self::default()
        };
        if let Some(version) = single("anthropic-version")? {
            if version != super::MESSAGES_VERSION
                || !matches!(
                    path.strip_prefix("/antigravity").unwrap_or(path),
                    "/v1/messages" | "/v1/messages/count_tokens"
                )
            {
                return Err(Capability);
            }
            intent.version = Some(Version::Messages);
        }
        let mut count = 0;
        for (key, version, path_allowed) in [
            (
                "anthropic-beta",
                Version::Messages,
                matches!(path, "/v1/messages" | "/v1/messages/count_tokens"),
            ),
            (
                "openai-beta",
                Version::OpenAi,
                path.ends_with("/chat/completions")
                    || path.ends_with("/responses")
                    || path.ends_with("/responses/input_tokens")
                    || path.ends_with("/responses/compact"),
            ),
        ] {
            for line in values(key) {
                if !path_allowed || intent.version.is_some_and(|v| v != version) {
                    return Err(Capability);
                }
                intent.version = Some(version);
                for value in line.to_str().map_err(|_| Invalid)?.split(',') {
                    count += 1;
                    if count > 16 || !token(value.trim()) {
                        return Err(Invalid);
                    }
                    intent.betas.insert(value.trim().to_owned());
                }
            }
        }
        for key in ["session_id", "x-session-id", "x-claude-code-session-id"] {
            if let Some(value) = single(key)? {
                if !(1..=128).contains(&value.len())
                    || !value.bytes().all(|b| b.is_ascii_graphic() && b != b',')
                {
                    return Err(Invalid);
                }
                let digest = Sha256::digest(value.as_bytes()).into();
                if intent
                    .session
                    .replace(digest)
                    .is_some_and(|old| old != digest)
                {
                    return Err(Invalid);
                }
            }
        }
        Ok(intent)
    }

    pub fn requires_beta(&self) -> bool {
        !self.betas.is_empty()
    }
}
