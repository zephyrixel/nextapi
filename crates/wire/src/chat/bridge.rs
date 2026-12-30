//! The supported text subset. Refuse unknown semantics at the boundary,
//! before creating a call. Both inputs use the normal Chat authorization path.
use inference::chat::{Chat, Function, Message, Parameters, Role, Tool};
mod history;
use history::{Content, Item, TextMessage};
use inference::chat::native::{Cache, Native, Reasoning, Thinking};
use serde::Deserialize;

fn previous(value: Option<String>) -> Option<Option<i64>> {
    match value {
        Some(id) => Some(Some(id.parse().ok().filter(|id| *id > 0)?)),
        None => Some(None),
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Chat,
    Responses,
    Messages,
    Live,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Input {
    Text(String),
    History(Vec<Item>),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum ResponseTool {
    Function {
        name: String,
        description: Option<String>,
        parameters: Parameters,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageTool {
    cache_control: Option<Cache>,
    name: String,
    description: Option<String>,
    input_schema: Parameters,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResponsesRequest {
    client_metadata: Option<ClientMetadata>,
    prompt_cache_key: Option<String>,
    reasoning: Option<Reasoning>,
    previous_response_id: Option<String>,
    #[serde(default)]
    retain_history: bool,
    #[serde(default)]
    tools: Vec<ResponseTool>,
    model: String,
    input: Input,
    instructions: Option<String>,
    max_output_tokens: Option<u32>,
    service_tier: Option<inference::chat::ServiceTier>,
    #[serde(default)]
    store: bool,
    #[serde(default)]
    stream: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClientMetadata {
    session_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    user_id: String,
}

fn hint(value: Option<String>) -> Option<Option<String>> {
    value
        .as_deref()
        .is_none_or(|s| {
            (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic() && b != b',')
        })
        .then_some(value)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountRequest {
    metadata: Option<Metadata>,
    cache_control: Option<Cache>,
    #[serde(default)]
    tools: Vec<MessageTool>,
    model: String,
    messages: Vec<TextMessage>,
    system: Option<Content>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessagesRequest {
    metadata: Option<Metadata>,
    thinking: Option<Thinking>,
    previous_message_id: Option<String>,
    #[serde(default)]
    retain_history: bool,
    cache_control: Option<Cache>,
    #[serde(default)]
    tools: Vec<MessageTool>,
    model: String,
    messages: Vec<TextMessage>,
    system: Option<Content>,
    max_tokens: u32,
    #[serde(default)]
    stream: bool,
}

fn with_system(system: Option<String>, mut messages: Vec<Message>) -> Vec<Message> {
    if let Some(content) = system {
        messages.insert(0, Message::System { content });
    }
    messages
}

impl ResponsesRequest {
    pub fn into_chat(self) -> Option<Chat> {
        if self.store {
            return None;
        }
        let mut messages = match self.input {
            Input::Text(content) => vec![Message::User { content }],
            Input::History(messages) => history::responses(messages)?,
        };
        if let Some(content) = self.instructions {
            messages.insert(0, Message::Instructions { content });
        }
        Some(Chat {
            native: Native {
                session: hint(self.client_metadata.map(|m| m.session_id))?,
                cache_key: hint(self.prompt_cache_key)?,
                reasoning: self.reasoning,
                previous: previous(self.previous_response_id)?,
                retain: self.retain_history,
                ..Native::default()
            },
            service_tier: self.service_tier,
            model: self.model,
            messages,
            tools: self
                .tools
                .into_iter()
                .map(
                    |ResponseTool::Function {
                         name,
                         description,
                         parameters,
                     }| Tool::Function {
                        function: Function {
                            name,
                            description,
                            parameters,
                        },
                    },
                )
                .collect(),
            max_tokens: self.max_output_tokens,
            stream: self.stream,
        })
    }
}

impl MessagesRequest {
    pub fn into_chat(self) -> Option<Chat> {
        if let Some(Thinking::Enabled { budget_tokens }) = &self.thinking
            && !(1024..self.max_tokens).contains(budget_tokens)
        {
            return None;
        }
        let mut chat = CountRequest {
            metadata: self.metadata,
            cache_control: self.cache_control,
            model: self.model,
            messages: self.messages,
            system: self.system,
            tools: self.tools,
        }
        .into_chat()?;
        chat.native.thinking = self.thinking;
        chat.native.previous = previous(self.previous_message_id)?;
        chat.native.retain = self.retain_history;
        chat.stream = self.stream;
        chat.max_tokens = Some(self.max_tokens);
        Some(chat)
    }
}

impl CountRequest {
    pub fn into_chat(self) -> Option<Chat> {
        let mut tools = self.tools;
        let tool_cache: Vec<_> = tools
            .iter_mut()
            .enumerate()
            .filter_map(|(i, t)| t.cache_control.take().map(|c| (i, c)))
            .collect();
        if tool_cache.len() + usize::from(self.cache_control.is_some()) > 4 {
            return None;
        }
        let system = match self.system {
            Some(value) => Some(value.text(Format::Messages)?),
            None => None,
        };
        Some(Chat {
            native: Native {
                session: hint(self.metadata.map(|m| m.user_id))?,
                cache: self.cache_control,
                tool_cache,
                ..Native::default()
            },
            service_tier: None,
            model: self.model,
            messages: with_system(system, history::messages(self.messages)?),
            tools: tools
                .into_iter()
                .map(|t| Tool::Function {
                    function: Function {
                        name: t.name,
                        description: t.description,
                        parameters: t.input_schema,
                    },
                })
                .collect(),
            max_tokens: None,
            stream: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn input_blocks_preserve_order_and_whitespace() {
        let request: ResponsesRequest = serde_json::from_value(json!({
            "model":"local","input":[{"role":"user","content":[
                {"type":"input_text","text":"甲 "},{"type":"input_text","text":"乙"}
            ]}]
        }))
        .unwrap();
        assert_eq!(
            request.into_chat().unwrap().messages[0].content(),
            Some("甲 乙")
        );
    }
}
