use serde::Deserialize;
use std::collections::BTreeSet;

pub const MESSAGES_VERSION: &str = "2023-06-01";

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
pub enum Version {
    #[serde(rename = "v1")]
    OpenAi,
    #[serde(rename = "2023-06-01")]
    Messages,
    #[serde(rename = "v1beta")]
    Gemini,
}

/// The sole representation of downstream hints outside the HTTP boundary.
#[derive(Clone, Default)]
pub struct Intent {
    pub version: Option<Version>,
    pub betas: BTreeSet<String>,
    pub session: Option<[u8; 32]>,
    pub socket: bool,
}

impl Intent {
    pub fn requires_beta(&self) -> bool {
        !self.betas.is_empty()
    }
}

pub fn beta_token(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
