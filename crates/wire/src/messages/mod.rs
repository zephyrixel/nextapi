//! Native Messages exchange with validated text and string-only function blocks.
mod request;
pub use request::{count_request, request, request_for};

use crate::{
    DecodeError as Error,
    chat::{Calls, LIMITS, Part},
    sse::{FrameState, Signal},
};
use inference::chat::{Tool, Usage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stop {
    EndTurn,
    MaxTokens,
    ToolUse,
}

impl Stop {
    fn validate(&self, calls: &Calls) -> Result<(), Error> {
        match self {
            Self::ToolUse => calls.complete(),
            _ if calls.items.is_empty() => Ok(()),
            _ => Err(Error::EventOrder),
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Meter {
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_read_input_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_creation_input_tokens: Option<u32>,
    input_tokens: u32,
    output_tokens: u32,
}

impl Meter {
    fn usage(&self) -> Result<Usage, Error> {
        let input = self
            .input_tokens
            .checked_add(self.cache_read_input_tokens.unwrap_or_default())
            .and_then(|v| v.checked_add(self.cache_creation_input_tokens.unwrap_or_default()))
            .ok_or(Error::Malformed)?;
        let total = input
            .checked_add(self.output_tokens)
            .filter(|n| *n > 0)
            .ok_or(Error::Malformed)?;
        Ok(Usage {
            cache_written: self.cache_creation_input_tokens,
            cached_input: self.cache_read_input_tokens,
            tier: None,
            total,
            input: Some(input),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Block {
    Thinking {
        thinking: String,
        signature: String,
    },
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: BTreeMap<String, String>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    role: String,
    model: String,
    content: Vec<Block>,
    stop_reason: Option<Stop>,
    stop_sequence: Option<()>,
    usage: Meter,
}

impl Document {
    fn bind(&mut self, call: i64, model: &str, upstream: Option<&str>) -> Result<(), Error> {
        if self.model != upstream.unwrap_or(model)
            || self.id.is_empty()
            || self.kind != "message"
            || self.role != "assistant"
        {
            return Err(Error::Malformed);
        }
        self.id = call.to_string();
        self.model = model.to_owned();
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Output {
    output_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_read_input_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_creation_input_tokens: Option<u32>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Terminal {
    stop_reason: Stop,
    stop_sequence: Option<()>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Delta {
    #[serde(rename = "thinking_delta")]
    Thinking { thinking: String },
    #[serde(rename = "signature_delta")]
    Signature { signature: String },
    #[serde(rename = "text_delta")]
    Text { text: String },
    #[serde(rename = "input_json_delta")]
    InputJson { partial_json: String },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Event {
    MessageStart { message: Document },
    ContentBlockStart { index: usize, content_block: Block },
    ContentBlockDelta { index: usize, delta: Delta },
    ContentBlockStop { index: usize },
    MessageDelta { delta: Terminal, usage: Output },
    MessageStop {},
    Ping {},
}

#[derive(Default, PartialEq)]
enum State {
    #[default]
    Start,
    Block(usize),
    Thinking(usize),
    Signed(usize),
    Text(usize),
    Tool(usize),
    Stop,
    Done,
}

#[derive(Default)]
pub struct Parser {
    frames: FrameState,
    state: State,
    calls: Calls,
    meter: Option<Meter>,
    pending: Vec<u8>,
    call: i64,
    upstream: Option<String>,
}

impl Parser {
    pub fn new(call: i64, tools: &[Tool]) -> Self {
        let mut parser = Self {
            call,
            ..Self::default()
        };
        parser.calls.declared = tools.to_vec();
        parser
    }

    pub fn tool_names(mut self, names: crate::adaptation::ToolNames) -> Self {
        self.calls.names = names;
        self
    }

    pub fn upstream(mut self, name: &str) -> Self {
        self.upstream = Some(name.to_owned());
        self
    }

    pub fn push(&mut self, bytes: &[u8], model: &str, stream: bool) -> Result<Vec<Part>, Error> {
        if !stream {
            if bytes.len() > LIMITS.total_bytes.saturating_sub(self.pending.len()) {
                return Err(Error::SizeLimit);
            }
            self.pending.extend(bytes);
            return Ok(Vec::new());
        }
        let mut ready = Vec::new();
        for signal in self.frames.push(bytes, &LIMITS)? {
            let Signal::Data { event, value } = signal else {
                continue;
            };
            let mut frame: Event = serde_json::from_str(&value).map_err(|_| Error::Malformed)?;
            let name = match (&self.state, &mut frame) {
                (State::Start, Event::MessageStart { message })
                    if message.content.is_empty() && message.stop_reason.is_none() =>
                {
                    message.bind(self.call, model, self.upstream.as_deref())?;
                    message.usage.usage()?;
                    self.meter = Some(message.usage);
                    self.state = State::Block(0);
                    "message_start"
                }
                (
                    State::Block(next),
                    Event::ContentBlockStart {
                        index,
                        content_block,
                    },
                ) if *next == *index => {
                    self.state = match content_block {
                        Block::Thinking {
                            thinking,
                            signature,
                        } if *index == 0 && thinking.is_empty() && signature.is_empty() => {
                            State::Thinking(*index)
                        }
                        Block::Text { text } if text.is_empty() => {
                            // Only the last text stop belongs to the withheld terminal.
                            if self.calls.items.is_empty() && !self.pending.is_empty() {
                                ready.push(Part::Data(std::mem::take(&mut self.pending)));
                            }
                            State::Text(*index)
                        }
                        Block::ToolUse { id, name, input } if input.is_empty() => {
                            self.calls.names.restore(name)?;
                            self.calls.begin(id, name)?;
                            State::Tool(*index)
                        }
                        _ => return Err(Error::EventOrder),
                    };
                    "content_block_start"
                }
                (
                    State::Thinking(active),
                    Event::ContentBlockDelta {
                        index,
                        delta: Delta::Thinking { .. },
                    },
                ) if *active == *index => "content_block_delta",
                (
                    State::Thinking(active),
                    Event::ContentBlockDelta {
                        index,
                        delta: Delta::Signature { signature },
                    },
                ) if *active == *index && !signature.is_empty() => {
                    self.state = State::Signed(*index);
                    "content_block_delta"
                }
                (
                    State::Text(active),
                    Event::ContentBlockDelta {
                        index,
                        delta: Delta::Text { .. },
                    },
                ) if *active == *index => "content_block_delta",
                (
                    State::Tool(active),
                    Event::ContentBlockDelta {
                        index,
                        delta: Delta::InputJson { partial_json },
                    },
                ) if *active == *index => {
                    // Content indices also count intervening text. A Messages
                    // stream can have only one active tool, always the latest.
                    self.calls
                        .append(self.calls.items.len() - 1, partial_json)?;
                    "content_block_delta"
                }
                (
                    State::Signed(active) | State::Text(active) | State::Tool(active),
                    Event::ContentBlockStop { index },
                ) if *active == *index => {
                    self.state = State::Block(*index + 1);
                    "content_block_stop"
                }
                (State::Block(1..), Event::MessageDelta { delta, usage }) => {
                    delta.stop_reason.validate(&self.calls)?;
                    let meter = self.meter.as_mut().ok_or(Error::EventOrder)?;
                    if usage.output_tokens < meter.output_tokens
                        || usage
                            .input_tokens
                            .is_some_and(|input| input != meter.input_tokens)
                        || usage.cache_read_input_tokens.is_some_and(|cached| {
                            cached != meter.cache_read_input_tokens.unwrap_or_default()
                        })
                        || usage.cache_creation_input_tokens.is_some_and(|v| {
                            v != meter.cache_creation_input_tokens.unwrap_or_default()
                        })
                    {
                        return Err(Error::Malformed);
                    }
                    meter.output_tokens = usage.output_tokens;
                    meter.usage()?;
                    self.state = State::Stop;
                    "message_delta"
                }
                (State::Stop, Event::MessageStop {}) => {
                    self.state = State::Done;
                    "message_stop"
                }
                (s, Event::Ping {}) if *s != State::Done && event.as_deref() == Some("ping") => {
                    continue;
                }
                _ => return Err(Error::EventOrder),
            };
            if event.as_deref() != Some(name) {
                return Err(Error::EventOrder);
            }
            let mut data = format!("event: {name}\ndata: ").into_bytes();
            serde_json::to_writer(&mut data, &frame).map_err(|_| Error::Malformed)?;
            data.extend_from_slice(b"\n\n");
            // Tool arguments may be fragmented. Withhold them until the
            // whole parallel set is valid and the exchange is settled.
            if !self.calls.items.is_empty()
                || matches!(self.state, State::Block(1..) | State::Stop | State::Done)
            {
                self.pending.extend(data);
            } else {
                ready.push(Part::Data(data));
            }
        }
        Ok(ready)
    }

    pub fn finish(mut self, model: &str, stream: bool) -> Result<Part, Error> {
        if stream {
            self.frames.finish()?;
            if self.state != State::Done {
                return Err(Error::Truncated);
            }
            return Ok(Part::Final {
                body: self.pending,
                units: self.meter.ok_or(Error::Truncated)?.usage()?,
            });
        }
        let mut reply: Document =
            serde_json::from_slice(&self.pending).map_err(|_| Error::Malformed)?;
        reply.bind(self.call, model, self.upstream.as_deref())?;
        if reply.content.is_empty() {
            return Err(Error::Malformed);
        }
        for (position, block) in reply.content.iter_mut().enumerate() {
            match block {
                Block::Thinking {
                    thinking,
                    signature,
                } => {
                    if position != 0
                        || thinking.is_empty()
                        || signature.is_empty()
                        || signature.len() > 65536
                    {
                        return Err(Error::Malformed);
                    }
                }
                Block::Text { .. } => {}
                Block::ToolUse { id, name, input } => {
                    let index = self.calls.items.len();
                    self.calls.names.restore(name)?;
                    self.calls.begin(id, name)?;
                    let args = serde_json::to_string(input).map_err(|_| Error::InvalidTool)?;
                    self.calls.append(index, &args)?;
                }
            }
        }
        reply
            .stop_reason
            .as_ref()
            .ok_or(Error::Malformed)?
            .validate(&self.calls)?;
        Ok(Part::Final {
            units: reply.usage.usage()?,
            body: serde_json::to_vec(&reply).map_err(|_| Error::Malformed)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fragmented_calls_are_private_until_the_entire_set_is_valid() {
        let tool = serde_json::from_value(json!({"type":"function","function":{
            "name":"read","parameters":{"type":"object","properties":{"item":{"type":"string"}},
                "required":["item"],"additionalProperties":false}}}))
        .unwrap();
        let events = [
            json!({"type":"message_start","message":{"type":"message","id":"source","role":"assistant",
                "model":"m","content":[],"usage":{"input_tokens":4,"output_tokens":0}}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"one","name":"read","input":{}}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":r#"{"item":"#}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":r#""value"}"#}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":8}}),
            json!({"type":"message_stop"}),
        ];
        let frames =
            events.map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()));
        let block = frames[1..5].concat();
        let second = block.replace(r#""index":0"#, r#""index":1"#);
        for invalid in [
            format!("{block}{second}"),
            second,
            block.replace("item", "other"),
            block.replace("read", "unknown"),
            block.replace("input_json_delta", "text_delta"),
            frames[1..3].concat() + &frames[4],
        ] {
            let mut parser = Parser::new(7, std::slice::from_ref(&tool));
            assert_eq!(
                parser.push(frames[0].as_bytes(), "m", true).unwrap().len(),
                1
            );
            let suffix = format!("{}{}", invalid, frames[5..].concat());
            assert!(parser.push(suffix.as_bytes(), "m", true).is_err());
        }
        let mut parser = Parser::new(7, &[tool]);
        let trailing = [
            json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"after"}}),
            json!({"type":"content_block_stop","index":1}),
        ];
        let tail = trailing
            .each_ref()
            .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
            .concat();
        let sequence = format!("{}{tail}{}", frames[..5].concat(), frames[5..].concat());
        assert_eq!(
            parser.push(sequence.as_bytes(), "m", true).unwrap().len(),
            1
        );
        let Part::Final { body, units } = parser.finish("m", true).unwrap() else {
            panic!()
        };
        assert_eq!(units.total, 12);
        let delivered = std::str::from_utf8(&body)
            .unwrap()
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(delivered[4..7], trailing);
        assert!(body.ends_with(frames[6].as_bytes()));
    }

    #[test]
    fn only_release_the_native_terminal_with_complete_usage_and_eof() {
        let events = [
            json!({"type":"message_start","message":{"type":"message","id":"source","role":"assistant",
                "model":"m","content":[],"usage":{"input_tokens":7,"output_tokens":1}}}),
            json!({"type":"ping"}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"答"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":3}}),
            json!({"type":"message_stop"}),
        ];
        let frames =
            events.map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()));
        let prefix = frames[..5].concat();
        let stop = &frames[6];
        let valid = frames[5..].concat();
        for suffix in [
            String::new(),
            stop.clone(),
            format!("{valid}{stop}"),
            valid.replace("output_tokens", "other"),
            valid.replace("output_tokens\":3", "output_tokens\":0"),
            valid.replace("event: message_stop", "event: ping"),
            valid,
        ] {
            let mut parser = Parser::new(5, &[]);
            let mut count = 0;
            for byte in prefix.as_bytes() {
                for frame in parser.push(&[*byte], "m", true).unwrap() {
                    assert!(matches!(frame, Part::Data(_)));
                    count += 1;
                }
            }
            assert_eq!(count, 3);
            let result = parser.push(suffix.as_bytes(), "m", true).and_then(|parts| {
                assert!(parts.is_empty());
                parser.finish("m", true)
            });
            if suffix == frames[5..].concat() {
                assert!(matches!(
                    result,
                    Ok(Part::Final {
                        units: Usage {
                            cache_written: None,
                            cached_input: None,
                            tier: None,
                            total: 10,
                            input: Some(7)
                        },
                        ..
                    })
                ));
            } else {
                assert!(result.is_err());
            }
        }
    }
}
