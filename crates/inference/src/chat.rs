pub mod native;
mod tools;
use std::collections::HashSet;
pub use tools::{Arguments, Function, Parameters, Tool, ToolCall};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    Developer,
    User,
    Assistant,
}
/// Byte ranges in the validated assistant text, indexed by how many
/// functions precede them in a block-oriented exchange.
#[derive(Clone, Debug)]
pub struct TextBlock {
    pub after_calls: usize,
    pub range: std::ops::Range<usize>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(tag = "role", rename_all = "lowercase", deny_unknown_fields)]
pub enum Message {
    // Responses instructions are separate from system turns on the wire.
    #[serde(rename(serialize = "system"), skip_deserializing)]
    Instructions {
        content: String,
    },
    Developer {
        content: String,
    },
    System {
        content: String,
    },
    User {
        content: String,
    },
    Assistant {
        #[serde(skip_serializing_if = "Option::is_none")]
        reasoning_content: Option<String>,
        #[serde(skip)]
        text_blocks: Vec<TextBlock>,
        #[serde(skip_serializing_if = "Option::is_none")]
        content: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tool_calls: Vec<ToolCall>,
    },
    Tool {
        tool_call_id: String,
        content: String,
    },
}

impl Message {
    pub fn content(&self) -> Option<&str> {
        match self {
            Self::Instructions { content }
            | Self::Developer { content }
            | Self::System { content }
            | Self::User { content }
            | Self::Tool { content, .. } => Some(content),
            Self::Assistant { content, .. } => content.as_deref(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    #[serde(skip)]
    pub native: native::Native,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<ServiceTier>,
    pub model: String,
    pub messages: Vec<Message>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Tool>,
    #[serde(default)]
    pub stream: bool,
    #[serde(
        alias = "max_completion_tokens",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_tokens: Option<u32>,
}

impl Chat {
    pub fn valid(&self) -> bool {
        self.service_tier != Some(ServiceTier::Priority)
            && !self.model.trim().is_empty()
            && self.model.len() <= 128
            && Tool::valid_set(&self.tools)
            && (!self.native.retain || !self.stream)
            && ((self.native.compact && self.native.previous.is_some() && self.messages.is_empty())
                || (1..=64).contains(&self.messages.len()) && self.valid_history())
            && self
                .max_tokens
                .is_none_or(|limit| (1..=4096).contains(&limit))
    }

    fn valid_history(&self) -> bool {
        let mut seen = HashSet::new();
        let mut pending = HashSet::new();
        let mut bytes = 0;
        for message in &self.messages {
            if message.content().is_some_and(|s| {
                s.trim().is_empty()
                    || s.len() > 16384
                    || s.chars().any(|c| c.is_control() && !c.is_whitespace())
            }) {
                return false;
            }
            match message {
                Message::Tool { tool_call_id, .. } => {
                    if !pending.remove(tool_call_id.as_str()) {
                        return false;
                    }
                }
                _ if !pending.is_empty() => return false,
                Message::Assistant {
                    content,
                    tool_calls,
                    ..
                } => {
                    if (content.is_none() && tool_calls.is_empty()) || tool_calls.len() > 16 {
                        return false;
                    }
                    for ToolCall::Function { id, function } in tool_calls {
                        bytes += function.arguments.len();
                        if id.trim().is_empty()
                            || id.len() > 128
                            || !seen.insert(id.as_str())
                            || bytes > 32 << 10
                            || !self.tools.iter().any(|t| {
                                let f = t.function();
                                f.name == function.name && f.accepts(&function.arguments)
                            })
                        {
                            return false;
                        }
                        pending.insert(id.as_str());
                    }
                }
                _ => {}
            }
        }
        pending.is_empty()
            && matches!(
                self.messages.last(),
                Some(Message::User { .. } | Message::Tool { .. })
            )
    }
}

/// A requested service class is a preference. Only the provider response
/// can establish the delivered class for billing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceTier {
    Default,
    Flex,
    Priority,
}

impl ServiceTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Flex => "flex",
            Self::Priority => "priority",
        }
    }
}

impl std::str::FromStr for ServiceTier {
    type Err = ();
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "default" => Ok(Self::Default),
            "flex" => Ok(Self::Flex),
            "priority" => Ok(Self::Priority),
            _ => Err(()),
        }
    }
}

/// Cumulative usage from one accepted attempt. A scalar alone is sufficient
/// for images and historical total-only tariffs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub tier: Option<ServiceTier>,
    pub total: u32,
    pub input: Option<u32>,
    /// A provider-confirmed subset of input, never additional units.
    pub cached_input: Option<u32>,
    pub cache_written: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    NotSent,
    Rejected,
    Unknown,
    Complete(Usage),
}

pub enum Part {
    Data(Vec<u8>),
    /// A complete, billable prefix. Its terminal is used only if the next
    /// segment is not requested.
    Checkpoint {
        body: Vec<u8>,
        units: Usage,
        next: u32,
    },
    Final {
        body: Vec<u8>,
        units: Usage,
    },
}
