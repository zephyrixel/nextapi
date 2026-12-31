//! Native options enter only through the respective protocol decoder.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Default, Debug)]
pub struct Native {
    pub session: Option<String>,
    pub cache_key: Option<String>,
    pub previous: Option<i64>,
    pub retain: bool,
    pub compact: bool,
    pub prefix: Vec<Value>,
    pub reasoning: Option<Reasoning>,
    pub thinking: Option<Thinking>,
    pub cache: Option<Cache>,
    pub tool_cache: Vec<(usize, Cache)>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reasoning {
    pub effort: Effort,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<Summary>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Summary {
    Auto,
    Concise,
    Detailed,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Thinking {
    Enabled { budget_tokens: u32 },
    Disabled {},
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Cache {
    Ephemeral {
        #[serde(skip_serializing_if = "Option::is_none")]
        ttl: Option<Ttl>,
    },
}
#[derive(Debug, Serialize, Deserialize)]
pub enum Ttl {
    #[serde(rename = "5m")]
    Short,
    #[serde(rename = "1h")]
    Long,
}
