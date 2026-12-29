//! Normalize client-supplied history. Association and schema validation run
//! once on the resulting Chat, including for native Chat and socket clients.
use super::*;
use inference::chat::{Arguments, TextBlock, ToolCall};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Item {
    Text(TextMessage),
    Function(FunctionItem),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum FunctionItem {
    FunctionCall {
        id: Option<String>,
        status: Option<String>,
        call_id: String,
        name: String,
        arguments: String,
    },
    FunctionCallOutput {
        call_id: String,
        output: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TextMessage {
    role: Role,
    content: Content,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Content {
    Plain(String),
    Blocks(Vec<Block>),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Block {
    InputText {
        text: String,
    },
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: BTreeMap<String, String>,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
    },
}

impl Content {
    pub(super) fn text(self, format: Format) -> Option<String> {
        match self {
            Self::Plain(text) => Some(text),
            Self::Blocks(parts) => parts
                .into_iter()
                .map(|part| match (format, part) {
                    (Format::Responses, Block::InputText { text })
                    | (Format::Messages, Block::Text { text }) => Some(text),
                    _ => None,
                })
                .collect(),
        }
    }
}

impl TextMessage {
    fn message(self, format: Format) -> Option<Message> {
        let content = self.content.text(format)?;
        Some(match self.role {
            Role::System if format == Format::Responses => Message::System { content },
            Role::System => return None,
            Role::User => Message::User { content },
            Role::Assistant => Message::Assistant {
                content: Some(content),
                text_blocks: vec![],
                tool_calls: vec![],
            },
        })
    }
}

pub(super) fn responses(items: Vec<Item>) -> Option<Vec<Message>> {
    let mut messages = Vec::new();
    for item in items {
        match item {
            Item::Text(text) => messages.push(text.message(Format::Responses)?),
            Item::Function(FunctionItem::FunctionCall {
                id,
                status,
                call_id,
                name,
                arguments,
            }) => {
                if status.as_deref().is_some_and(|s| s != "completed")
                    || id.is_some_and(|id| id.is_empty() || id.len() > 128)
                {
                    return None;
                }
                let call = ToolCall::Function {
                    id: call_id,
                    function: Arguments { name, arguments },
                };
                if let Some(Message::Assistant {
                    content: None,
                    tool_calls,
                    ..
                }) = messages.last_mut()
                {
                    tool_calls.push(call);
                } else {
                    messages.push(Message::Assistant {
                        content: None,
                        text_blocks: vec![],
                        tool_calls: vec![call],
                    });
                }
            }
            Item::Function(FunctionItem::FunctionCallOutput { call_id, output }) => {
                messages.push(Message::Tool {
                    tool_call_id: call_id,
                    content: output,
                });
            }
        }
    }
    Some(messages)
}

pub(super) fn messages(history: Vec<TextMessage>) -> Option<Vec<Message>> {
    let mut messages = Vec::new();
    for message in history {
        match message {
            TextMessage {
                role: Role::Assistant,
                content: Content::Blocks(parts),
            } => {
                let mut text_blocks = Vec::new();
                let mut content = None;
                let mut tool_calls = Vec::new();
                for block in parts {
                    match block {
                        Block::Text { text } => {
                            let joined = content.get_or_insert_with(String::new);
                            let start = joined.len();
                            joined.push_str(&text);
                            text_blocks.push(TextBlock {
                                after_calls: tool_calls.len(),
                                range: start..joined.len(),
                            });
                        }
                        Block::ToolUse { id, name, input } => {
                            let arguments = serde_json::to_string(&input).ok()?;
                            tool_calls.push(ToolCall::Function {
                                id,
                                function: Arguments { name, arguments },
                            });
                        }
                        _ => return None,
                    }
                }
                messages.push(Message::Assistant {
                    content,
                    text_blocks,
                    tool_calls,
                });
            }
            TextMessage {
                role: Role::User,
                content: Content::Blocks(parts),
            } if matches!(parts.first(), Some(Block::ToolResult { .. })) => {
                for block in parts {
                    let Block::ToolResult {
                        tool_use_id,
                        content,
                    } = block
                    else {
                        return None;
                    };
                    messages.push(Message::Tool {
                        tool_call_id: tool_use_id,
                        content,
                    });
                }
            }
            other => messages.push(other.message(Format::Messages)?),
        }
    }
    Some(messages)
}
