//! Stateless native Responses. Only the public projection of a validated
//! snapshot is emitted. The terminal stays private until clean EOF.
mod request;
mod stream;
pub use request::{count_request, request};

use crate::{
    DecodeError as Error,
    chat::{Calls, LIMITS, Part},
    sse::{FrameState, Signal},
};
use inference::chat::{ServiceTier, Tool, Usage};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct InputDetails {
    cached_tokens: u32,
}

#[derive(Serialize, Deserialize)]
struct OutputDetails {
    reasoning_tokens: u32,
}

#[derive(Serialize, Deserialize)]
struct Meter {
    input_tokens: u32,
    output_tokens: u32,
    total_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_tokens_details: Option<InputDetails>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_tokens_details: Option<OutputDetails>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Status {
    InProgress,
    Completed,
    Incomplete,
}

#[derive(Serialize, Deserialize)]
struct Incomplete {
    reason: String,
}

#[derive(Serialize, Deserialize)]
struct Response {
    id: String,
    object: String,
    created_at: u64,
    model: String,
    status: Status,
    error: Option<()>,
    incomplete_details: Option<Incomplete>,
    output: Vec<Item>,
    usage: Option<Meter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    service_tier: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Item {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<Status>,
    #[serde(flatten)]
    output: Output,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Output {
    Message {
        role: String,
        content: Vec<Text>,
    },
    FunctionCall {
        call_id: String,
        name: String,
        arguments: String,
    },
    // No summaries or encrypted reasoning are requested or relayed.
    Reasoning {
        summary: [(); 0],
    },
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum TextKind {
    OutputText,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Text {
    #[serde(rename = "type")]
    kind: TextKind,
    text: String,
    #[serde(default)]
    annotations: [(); 0],
}

impl Response {
    fn project(&mut self, upstream: &str, model: &str, call: i64) -> Result<(), Error> {
        if self.model != upstream || self.object != "response" || !valid_id(&self.id) {
            return Err(Error::ModelConflict);
        }
        self.model = model.to_owned();
        self.id = call.to_string();
        for (index, item) in self.output.iter_mut().enumerate() {
            item.id = format!("{call}.{index}");
        }
        Ok(())
    }

    fn validate(&self, tools: &[Tool]) -> Result<Usage, Error> {
        match (self.status, &self.incomplete_details) {
            (Status::Completed, None) if !self.output.is_empty() => {}
            (Status::Incomplete, Some(details)) if details.reason == "max_output_tokens" => {}
            _ => return Err(Error::EventOrder),
        }
        let mut calls = Calls::default();
        calls.declared = tools.to_vec();
        let mut ids = std::collections::HashSet::new();
        for item in &self.output {
            if !valid_id(&item.id)
                || !ids.insert(&item.id)
                || item.status == Some(Status::InProgress)
                || (item.status == Some(Status::Incomplete) && self.status != Status::Incomplete)
            {
                return Err(Error::EventOrder);
            }
            match &item.output {
                Output::Message { role, content } if role == "assistant" && !content.is_empty() => {
                }
                Output::Reasoning { .. } => {}
                Output::FunctionCall {
                    call_id,
                    name,
                    arguments,
                } if item.status != Some(Status::Incomplete) => {
                    let index = calls.items.len();
                    calls.begin(call_id, name)?;
                    calls.append(index, arguments)?;
                }
                _ => return Err(Error::Malformed),
            }
        }
        if !calls.items.is_empty() {
            calls.complete()?;
        }
        let meter = self.usage.as_ref().ok_or(Error::Truncated)?;
        let cached = meter.input_tokens_details.as_ref().map(|d| d.cached_tokens);
        if meter.total_tokens == 0
            || meter.input_tokens.checked_add(meter.output_tokens) != Some(meter.total_tokens)
            || cached.is_some_and(|n| n > meter.input_tokens)
            || meter
                .output_tokens_details
                .as_ref()
                .is_some_and(|d| d.reasoning_tokens > meter.output_tokens)
        {
            return Err(Error::Malformed);
        }
        Ok(Usage {
            tier: self
                .service_tier
                .as_deref()
                .map(str::parse::<ServiceTier>)
                .transpose()
                .map_err(|_| Error::Malformed)?,
            total: meter.total_tokens,
            input: Some(meter.input_tokens),
            cached_input: cached,
        })
    }
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 128 && !id.chars().any(char::is_control)
}

pub struct Parser {
    call: i64,
    upstream: Option<String>,
    tools: Vec<Tool>,
    document: Vec<u8>,
    frames: FrameState,
    stream: stream::Stream,
    terminal: Option<Part>,
}

impl Parser {
    pub fn new(call: i64, tools: &[Tool]) -> Self {
        Self {
            call,
            upstream: None,
            tools: tools.to_vec(),
            document: Vec::new(),
            frames: FrameState::default(),
            stream: stream::Stream::default(),
            terminal: None,
        }
    }

    pub fn upstream(mut self, name: &str) -> Self {
        self.upstream = Some(name.to_owned());
        self
    }

    pub fn push(&mut self, bytes: &[u8], model: &str, stream: bool) -> Result<Vec<Part>, Error> {
        if !stream {
            if bytes.len() > LIMITS.total_bytes.saturating_sub(self.document.len()) {
                return Err(Error::SizeLimit);
            }
            self.document.extend_from_slice(bytes);
            return Ok(vec![]);
        }
        let mut ready = Vec::new();
        for signal in self.frames.push(bytes, &LIMITS)? {
            let Signal::Data { event, value } = signal else {
                continue;
            };
            if self.terminal.is_some() {
                return Err(Error::EventOrder);
            }
            match self.event(event.as_deref(), &value, model)? {
                part @ Part::Data(_) => ready.push(part),
                terminal => self.terminal = Some(terminal),
            }
        }
        Ok(ready)
    }

    pub fn finish(self, model: &str, stream: bool) -> Result<Part, Error> {
        if stream {
            self.frames.finish()?;
            return self.terminal.ok_or(Error::Truncated);
        }
        let mut response: Response =
            serde_json::from_slice(&self.document).map_err(|_| Error::Malformed)?;
        let units = response.validate(&self.tools)?;
        response.project(self.upstream.as_deref().unwrap_or(model), model, self.call)?;
        let body = serde_json::to_vec(&response).map_err(|_| Error::Malformed)?;
        Ok(Part::Final { body, units })
    }
}

#[cfg(test)]
mod tests;
