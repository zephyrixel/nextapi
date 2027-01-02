use super::Binding;
use chrono::{DateTime, Duration, Utc};

pub struct Stored {
    pub binding: Binding,
    pub model: String,
    pub sealed: Vec<u8>,
    pub expires_at: DateTime<Utc>,
    pub tokens: Option<i64>,
    pub version: i64,
}

pub fn model_matches(requested: &str, stored: &str) -> bool {
    requested.is_empty() || requested == stored
}

pub fn renewal_seconds(previous: DateTime<Utc>, requested: DateTime<Utc>) -> Option<u32> {
    let millis = (requested - previous).num_milliseconds().max(0);
    Some(u32::try_from(millis + 999).ok()? / 1000)
}

pub fn cache_created(now: DateTime<Utc>, expiry: DateTime<Utc>, seconds: u32) -> bool {
    expiry > now && expiry <= now + Duration::seconds(i64::from(seconds) + 5)
}

pub fn interaction_expiry(now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::days(30)
}

pub fn valid_remote(kind: &str, remote: &str) -> bool {
    let suffix = if kind == "cache" {
        let Some(suffix) = remote.strip_prefix("cachedContents/") else {
            return false;
        };
        suffix
    } else {
        remote
    };
    !suffix.is_empty()
        && suffix.len() <= 512
        && suffix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}

pub enum Change {
    Create {
        kind: &'static str,
        upstream: String,
        sealed: Vec<u8>,
        authorization_generation: i64,
        expires_at: DateTime<Utc>,
        tokens: Option<i64>,
    },
    Update {
        id: i64,
        expires_at: DateTime<Utc>,
    },
    Delete {
        id: i64,
    },
}

impl Change {
    pub fn renewal(
        id: i64,
        requested: Option<DateTime<Utc>>,
        actual: DateTime<Utc>,
    ) -> Option<Self> {
        (requested == Some(actual)).then_some(Self::Update {
            id,
            expires_at: actual,
        })
    }
}

pub fn valid_ttl(seconds: u32) -> bool {
    (1..=86400).contains(&seconds)
}
pub fn valid_expiry(now: DateTime<Utc>, expiry: DateTime<Utc>) -> bool {
    expiry > now && expiry <= now + Duration::days(1)
}
