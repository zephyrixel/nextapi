//! Text turns and client-executed functions. Only an outstanding tool batch
//! needs connection-local history. Reconnecting clients supply explicit turns.
use crate::DecodeError as Error;
use inference::chat::{Arguments, Chat, Function, Message, Tool, ToolCall};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields, rename_all_fields = "camelCase")]
enum Command {
    Setup {
        setup: Setup,
    },
    Turn {
        request_id: String,
        client_content: Content,
    },
    Results {
        request_id: String,
        tool_response: Results,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    model: String,
    #[serde(default)]
    tools: Vec<Declarations>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Declarations {
    function_declarations: Vec<Function>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Content {
    turns: Vec<Turn>,
    turn_complete: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Turn {
    role: Role,
    parts: Vec<Part>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    User,
    Model,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Part {
    Text(String),
    FunctionCall(Call),
    FunctionResponse(Response),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    id: String,
    name: String,
    args: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Results {
    function_responses: Vec<Response>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    id: String,
    name: String,
    response: Output,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Output {
    output: String,
}

fn assistant(calls: Vec<Call>) -> Message {
    let tool_calls = calls
        .into_iter()
        .map(|c| ToolCall::Function {
            id: c.id,
            function: Arguments {
                name: c.name,
                arguments: serde_json::json!(c.args).to_string(),
            },
        })
        .collect();
    Message::Assistant {
        reasoning_content: None,
        text_blocks: vec![],
        content: None,
        tool_calls,
    }
}

fn results(messages: &mut Vec<Message>, batch: Vec<Response>) -> Result<(), Error> {
    let Some(Message::Assistant { tool_calls, .. }) = messages.last() else {
        return Err(Error::Malformed);
    };
    // Chat::valid also checks completeness, uniqueness and the function schema.
    if batch.is_empty()
        || batch.len() != tool_calls.len()
        || batch.iter().any(|r| {
            !tool_calls
                .iter()
                .any(|ToolCall::Function { id, function }| id == &r.id && function.name == r.name)
        })
    {
        return Err(Error::Malformed);
    }
    messages.extend(batch.into_iter().map(|r| Message::Tool {
        tool_call_id: r.id,
        content: r.response.output,
    }));
    Ok(())
}

impl Content {
    fn messages(self) -> Result<Vec<Message>, Error> {
        if !self.turn_complete {
            return Err(Error::Malformed);
        }
        let mut messages = Vec::new();
        for turn in self.turns {
            let mut text = String::new();
            let mut calls = Vec::new();
            let mut replies = Vec::new();
            for part in turn.parts {
                match (&turn.role, part) {
                    (_, Part::Text(s)) if !s.is_empty() => text.push_str(&s),
                    (Role::Model, Part::FunctionCall(call)) => calls.push(call),
                    (Role::User, Part::FunctionResponse(reply)) => replies.push(reply),
                    _ => return Err(Error::Malformed),
                }
            }
            if !text.is_empty() && calls.is_empty() && replies.is_empty() {
                messages.push(match turn.role {
                    Role::User => Message::User { content: text },
                    Role::Model => Message::Assistant {
                        reasoning_content: None,
                        text_blocks: vec![],
                        content: Some(text),
                        tool_calls: Vec::new(),
                    },
                });
            } else if text.is_empty() && !calls.is_empty() {
                messages.push(assistant(calls));
            } else if text.is_empty() {
                results(&mut messages, replies)?;
            } else {
                return Err(Error::Malformed);
            }
        }
        Ok(messages)
    }
}

#[derive(Default)]
pub struct LiveSession {
    model: Option<String>,
    tools: Vec<Tool>,
    pending: Vec<Message>,
}

impl LiveSession {
    pub fn parse(&mut self, raw: &str) -> Result<Option<(String, Chat)>, Error> {
        let command = serde_json::from_str(raw).map_err(|_| Error::Malformed)?;
        let (id, messages) = match command {
            Command::Setup { setup } if self.model.is_none() => {
                let model = setup
                    .model
                    .strip_prefix("models/")
                    .ok_or(Error::Malformed)?;
                if model.trim().is_empty()
                    || model.len() > 128
                    || model.contains('/')
                    || setup
                        .tools
                        .iter()
                        .any(|g| g.function_declarations.is_empty())
                {
                    return Err(Error::Malformed);
                }
                let tools: Vec<_> = setup
                    .tools
                    .into_iter()
                    .flat_map(|g| g.function_declarations)
                    .map(|function| Tool::Function { function })
                    .collect();
                if !Tool::valid_set(&tools) {
                    return Err(Error::Malformed);
                }
                self.model = Some(model.to_owned());
                self.tools = tools;
                return Ok(None);
            }
            Command::Turn {
                request_id,
                client_content,
            } => {
                if !self.pending.is_empty() {
                    return Err(Error::EventOrder);
                }
                (request_id, client_content.messages()?)
            }
            Command::Results {
                request_id,
                tool_response,
            } => {
                let mut messages = self.pending.clone();
                results(&mut messages, tool_response.function_responses)?;
                (request_id, messages)
            }
            _ => return Err(Error::Malformed),
        };
        Ok(Some((
            id,
            Chat {
                native: Default::default(),
                service_tier: None,
                model: self.model.clone().ok_or(Error::Malformed)?,
                messages,
                tools: self.tools.clone(),
                max_tokens: None,
                stream: true,
            },
        )))
    }

    // Observe only the local renderer's committed output. A rejected turn
    // must leave the outstanding batch available for a corrected response.
    pub fn delivered(&mut self, event: &str, history: &mut Vec<Message>) -> Result<(), Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Event {
            tool_call: Option<Batch>,
            server_content: Option<ServerContent>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Batch {
            function_calls: Vec<Call>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct ServerContent {
            turn_complete: Option<bool>,
        }

        let e: Event = serde_json::from_str(event).map_err(|_| Error::Malformed)?;
        if let Some(batch) = e.tool_call {
            history.push(assistant(batch.function_calls));
        }
        if e.server_content
            .is_some_and(|c| c.turn_complete == Some(true))
        {
            self.pending = if matches!(history.last(), Some(Message::Assistant { .. })) {
                std::mem::take(history)
            } else {
                Vec::new()
            };
        }
        Ok(())
    }
}
