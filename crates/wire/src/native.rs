//! Metered requests share the supervisor, while retaining each protocol's
//! own body and terminal semantics.
use crate::chat::Format;
use inference::chat::{Chat, Tool};
use serde::{Deserialize, Serialize};

pub mod action;
pub mod embeddings;
pub mod generate;
pub mod system_one;

pub enum Input {
    Action(Box<action::Action>),
    Conversation(Chat, Format),
    Embeddings(Embeddings),
    Generate {
        model: String,
        body: Generate,
        stream: bool,
    },
}

impl Input {
    pub fn moderation_text(&self, recent: usize) -> String {
        match self {
            Self::Conversation(c, _) => {
                let start = if recent == 0 {
                    0
                } else {
                    c.messages
                        .iter()
                        .enumerate()
                        .rev()
                        .filter(|(_, m)| matches!(m, ::inference::chat::Message::User { .. }))
                        .nth(recent - 1)
                        .map_or(0, |(i, _)| i)
                };
                c.messages[start..]
                    .iter()
                    .filter_map(|m| m.content())
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Self::Action(action) => {
                let body = &action.body;
                if action.kind == action::Kind::SystemOne {
                    return body.to_string();
                }
                let mut texts: Vec<_> = [
                    "query",
                    "input",
                    "text",
                    "prompt",
                    "instructions",
                    "system_instruction",
                ]
                .iter()
                .filter_map(|key| body[*key].as_str())
                .collect();
                for content in body["contents"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .chain(body.get("systemInstruction"))
                {
                    if let Some(parts) = content["parts"].as_array() {
                        texts.extend(parts.iter().filter_map(|p| p["text"].as_str()));
                    }
                }
                texts.join("\n")
            }
            Self::Embeddings(e) => e.texts().join("\n"),
            Self::Generate { body, .. } => body.prompt_text(recent),
        }
    }

    pub fn countable(&self) -> bool {
        self.valid()
            && !match self {
                Input::Conversation(c, _) => {
                    c.stream
                        || c.native.retain
                        || c.native.reasoning.is_some()
                        || c.max_tokens.is_some()
                        || c.service_tier.is_some()
                }
                Input::Generate { body, .. } => {
                    body.max_output().is_some() || body.cached_content.is_some()
                }
                _ => true,
            }
    }
    pub fn compact(&self) -> bool {
        matches!(self,Self::Conversation(c,_) if c.native.compact)
    }

    pub fn operation(&self) -> &'static str {
        match self {
            Self::Action(a) if a.proxy => "proxy_search",
            Self::Action(a) => a.kind.operation(),
            Self::Conversation(_, format) => match format {
                Format::Chat => "chat",
                Format::Responses => "responses",
                Format::Messages => "messages",
                Format::Live => "live",
            },
            Self::Embeddings(_) => "embeddings",
            Self::Generate { .. } => "generateContent",
        }
    }

    pub fn model(&self) -> &str {
        match self {
            Self::Action(a) => &a.model,
            Self::Conversation(c, _) => &c.model,
            Self::Embeddings(e) => &e.model,
            Self::Generate { model, .. } => model,
        }
    }

    pub fn stream(&self) -> bool {
        match self {
            Self::Conversation(c, _) => c.stream,
            Self::Embeddings(_) | Self::Action(_) => false,
            Self::Generate { stream, .. } => *stream,
        }
    }

    pub fn tools(&self) -> &[Tool] {
        match self {
            Self::Conversation(c, _) => &c.tools,
            _ => &[],
        }
    }

    pub fn valid(&self) -> bool {
        ((1..=128).contains(&self.model().len())
            || matches!(self,Self::Action(a) if a.reference.is_some()))
            && match self {
                Self::Action(a) => a.body.is_object(),
                Self::Conversation(c, _) => c.valid(),
                Self::Embeddings(e) => {
                    let texts = e.texts();
                    (1..=64).contains(&texts.len())
                        && texts.iter().all(|s| valid_text(s))
                        && e.encoding_format.as_deref().is_none_or(|v| v == "float")
                        && e.dimensions.is_none_or(|d| (1..=4096).contains(&d))
                }
                Self::Generate { body, .. } => body.valid(),
            }
    }
}

fn valid_text(s: &str) -> bool {
    !s.trim().is_empty()
        && s.len() <= 16384
        && !s.chars().any(|c| c.is_control() && !c.is_whitespace())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Embeddings {
    model: String,
    input: Texts,
    encoding_format: Option<String>,
    pub dimensions: Option<u32>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Texts {
    One(String),
    Many(Vec<String>),
}

impl Embeddings {
    pub fn texts(&self) -> &[String] {
        match &self.input {
            Texts::One(v) => std::slice::from_ref(v),
            Texts::Many(v) => v,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Generate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_instruction: Option<Content>,
    contents: Vec<Content>,
    #[serde(skip_serializing_if = "Option::is_none")]
    generation_config: Option<GenerationConfig>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GenerationConfig {
    max_output_tokens: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    parts: Vec<Text>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Text {
    text: String,
}

impl Content {
    fn valid(&self) -> bool {
        (1..=64).contains(&self.parts.len()) && self.parts.iter().all(|p| valid_text(&p.text))
    }
}

impl Generate {
    /// Gemini accepts either bare contents or a complete GenerateContentRequest.
    /// With an instruction, bare contents alone would undercount the input.
    pub fn count_request(&self, model: &str) -> Option<Vec<u8>> {
        if self.cached_content.is_some() || self.max_output().is_some() {
            return None;
        }
        if self.system_instruction.is_none() {
            return serde_json::to_vec(self).ok();
        }
        let mut request = serde_json::to_value(self).ok()?;
        request["model"] = format!("models/{model}").into();
        serde_json::to_vec(&serde_json::json!({"generateContentRequest":request})).ok()
    }

    pub fn prompt_text(&self, recent: usize) -> String {
        let start = if recent == 0 {
            0
        } else {
            self.contents.len().saturating_sub(recent)
        };
        self.system_instruction
            .iter()
            .chain(&self.contents[start..])
            .flat_map(|c| c.parts.iter().map(|p| p.text.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn max_output(&self) -> Option<u32> {
        self.generation_config.as_ref().map(|c| c.max_output_tokens)
    }

    pub fn valid(&self) -> bool {
        let len = self.contents.len();
        (1..=64).contains(&len)
            && len % 2 == 1
            && self.max_output().is_none_or(|n| n > 0)
            && self.system_instruction.as_ref().is_none_or(|system| {
                self.cached_content.is_none() && system.valid() && system.role.is_none()
            })
            && self.contents.iter().enumerate().all(|(i, c)| {
                let expected = if i % 2 == 0 { "user" } else { "model" };
                (c.role.as_deref() == Some(expected) || len == 1 && c.role.is_none()) && c.valid()
            })
    }
}

pub mod objects;
pub mod search;
