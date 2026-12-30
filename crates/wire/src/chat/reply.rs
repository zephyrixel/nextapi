mod render;
mod tools;
use super::Format;
use crate::{
    DecodeBudget, DecodeError as Error,
    sse::{FrameState, Signal},
};
use inference::chat::ServiceTier;
use serde::{Deserialize, Serialize};

pub const LIMITS: DecodeBudget = DecodeBudget {
    total_bytes: 1 << 20,
    event_bytes: 64 << 10,
    batch_events: 512,
    depth: 16,
    tool_bytes: 32 << 10,
};

#[derive(Clone, Copy, Deserialize, Serialize)]
struct PromptDetails {
    cached_tokens: Option<u32>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
struct Usage {
    #[serde(skip_serializing_if = "Option::is_none")]
    prompt_tokens_details: Option<PromptDetails>,
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Text {
    // These fields are often null or empty in an ordinary Chat completion.
    // A non-empty refusal or annotation needs an explicit representation.
    #[serde(default, skip_serializing, rename = "refusal")]
    _refusal: Option<()>,
    #[serde(default, skip_serializing, rename = "annotations")]
    _annotations: Option<[(); 0]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tool_calls: Vec<tools::Fragment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_content: Option<String>,
}
#[derive(Deserialize, Serialize)]
struct Choice {
    index: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<Text>,
    #[serde(skip_serializing_if = "Option::is_none")]
    delta: Option<Text>,
    finish_reason: Option<String>,
}
#[derive(Deserialize, Serialize)]
struct Reply {
    #[serde(skip_serializing_if = "Option::is_none")]
    service_tier: Option<ServiceTier>,
    id: String,
    model: String,
    object: String,
    created: i64,
    choices: Vec<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<Usage>,
}

pub enum Part {
    Data(Vec<u8>),
    /// A complete, billable prefix. Its terminal is used only if the next
    /// segment is not requested.
    Checkpoint {
        body: Vec<u8>,
        units: inference::chat::Usage,
        next: u32,
    },
    Final {
        body: Vec<u8>,
        units: inference::chat::Usage,
    },
}

/// Hold the stop and usage frames until the terminator and EOF agree.
/// A half-frame, duplicate stop or changed source never produces success.
#[derive(Default)]
pub struct ResponseDecoder {
    renderer: render::Renderer,
    calls: super::Calls,
    frames: FrameState,
    source: Option<String>,
    upstream: Option<String>,
    pending: Vec<u8>,
    tier: Option<ServiceTier>,
    usage: Option<inference::chat::Usage>,
    previous: Option<(inference::chat::Usage, u32)>,
    resumable: bool,
    stopped: bool,
    done: bool,
}

impl ResponseDecoder {
    pub fn new(format: Format, call: i64, tools: &[inference::chat::Tool]) -> Self {
        let mut decoder = Self {
            renderer: render::Renderer {
                format,
                call,
                ..Default::default()
            },
            ..Default::default()
        };
        decoder.calls.declared = tools.to_vec();
        decoder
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
            return Ok(vec![]);
        }
        let mut ready = vec![];
        for signal in self.frames.push(bytes, &LIMITS)? {
            let Signal::Data { event, value } = signal else {
                continue;
            };
            if self.done || event.is_some() {
                return Err(Error::EventOrder);
            }
            if value == "[DONE]" {
                if !self.stopped || self.usage.is_none() {
                    return Err(Error::Truncated);
                }
                self.done = true;
                continue;
            }
            let frame = self.parse(value.as_bytes(), model, true)?;
            if self.stopped {
                self.pending.extend(frame)
            } else if !frame.is_empty() {
                ready.push(Part::Data(frame))
            }
        }
        Ok(ready)
    }

    fn parse(&mut self, bytes: &[u8], model: &str, stream: bool) -> Result<Vec<u8>, Error> {
        let mut reply: Reply = serde_json::from_slice(bytes).map_err(|_| Error::Malformed)?;
        if reply.model != self.upstream.as_deref().unwrap_or(model)
            || reply.object
                != if stream {
                    "chat.completion.chunk"
                } else {
                    "chat.completion"
                }
            || reply.id.is_empty()
            || self.source.get_or_insert_with(|| reply.id.clone()) != &reply.id
        {
            return Err(Error::ModelConflict);
        }
        if self.upstream.is_some() {
            reply.model = model.to_owned();
            reply.id = self.renderer.call.to_string();
        }
        if let Some(tier) = reply.service_tier
            && *self.tier.get_or_insert(tier) != tier
        {
            return Err(Error::Malformed);
        }
        match reply.choices.as_mut_slice() {
            [choice] if !self.stopped && choice.index == 0 => {
                let text = match (&mut choice.message, &mut choice.delta, stream) {
                    (None, Some(text), true) => text,
                    (Some(text), None, false)
                        if text.content.is_some() || !text.tool_calls.is_empty() =>
                    {
                        text
                    }
                    _ => return Err(Error::Malformed),
                };
                if text.role.as_deref().is_some_and(|r| r != "assistant") {
                    return Err(Error::Malformed);
                }
                self.calls.observe(
                    &mut text.tool_calls,
                    text.content.as_ref().is_some_and(|c| !c.is_empty()),
                    stream,
                )?;
                match choice.finish_reason.as_deref() {
                    Some("tool_calls") => {
                        self.calls.complete()?;
                        self.stopped = true;
                    }
                    Some(reason @ ("stop" | "length")) if self.calls.items.is_empty() => {
                        self.stopped = true;
                        // No business data may be lost when withholding this stop.
                        self.resumable = reason == "length"
                            && text.role.is_none()
                            && text.content.as_deref().unwrap_or_default().is_empty();
                    }
                    None if stream
                        && (text.role.is_some()
                            || text.content.is_some()
                            || !text.tool_calls.is_empty()) => {}
                    _ => return Err(Error::EventOrder),
                }
            }
            [] if self.stopped && reply.usage.is_some() => {}
            _ => return Err(Error::EventOrder),
        }
        if let Some(u) = &reply.usage {
            let cached_input = u.prompt_tokens_details.and_then(|d| d.cached_tokens);
            if !self.stopped
                || u.total_tokens == 0
                || cached_input.is_some_and(|cached| cached > u.prompt_tokens)
                || self.usage.is_some()
                || u.prompt_tokens.checked_add(u.completion_tokens) != Some(u.total_tokens)
            {
                return Err(Error::Malformed);
            }
            if let Some((prior, allowed)) = self.previous
                && (Some(u.prompt_tokens) != prior.input
                    || cached_input != prior.cached_input
                    || self.tier != prior.tier
                    || u.total_tokens <= prior.total
                    || u.total_tokens > allowed)
            {
                return Err(Error::Malformed);
            }
            self.usage = Some(inference::chat::Usage {
                total: u.total_tokens,
                input: Some(u.prompt_tokens),
                cache_written: None,
                cached_input,
                tier: self.tier,
            });
        }
        if self.renderer.format != Format::Chat {
            if !self.calls.items.is_empty() {
                return self.renderer.functions(&reply, stream, &self.calls.items);
            }
            // An assistant role alone does not tell us which block to open.
            if !self.calls.declared.is_empty()
                && !self.stopped
                && reply
                    .choices
                    .first()
                    .and_then(|c| c.delta.as_ref())
                    .is_some_and(|d| d.content.as_deref().unwrap_or_default().is_empty())
            {
                return Ok(Vec::new());
            }
        }
        self.renderer.render(&reply, stream)
    }

    /// A local pull stream has a complete Chat SSE document at each boundary.
    /// Keep the same source, byte budget and cumulative meter across documents.
    pub fn checkpoint(&mut self, next: u32, max_output: u32) -> Result<Part, Error> {
        let used = self.usage.ok_or(Error::Truncated)?;
        let allowed = self.previous.map_or(max_output.max(30), |(_, bound)| bound);
        if self.renderer.format != Format::Chat
            || !self.calls.declared.is_empty()
            || !self.resumable
            || used.total == 0
            || used.total > allowed
            || next <= allowed
            || next
                > used
                    .input
                    .ok_or(Error::Malformed)?
                    .saturating_add(max_output)
        {
            return Err(Error::EventOrder);
        }
        self.end_stream()?;
        self.previous = Some((used, next));
        self.stopped = false;
        self.resumable = false;
        self.done = false;
        self.usage = None;
        self.tier = None;
        Ok(Part::Checkpoint {
            body: std::mem::take(&mut self.pending),
            units: used,
            next,
        })
    }

    fn end_stream(&mut self) -> Result<(), Error> {
        self.frames.finish()?;
        if !self.done {
            return Err(Error::Truncated);
        }
        if self.renderer.format == Format::Chat {
            self.pending.extend(b"data: [DONE]\n\n");
        }
        Ok(())
    }

    pub fn finish(mut self, model: &str, stream: bool) -> Result<Part, Error> {
        let body = if stream {
            self.end_stream()?;
            self.pending
        } else {
            let document = std::mem::take(&mut self.pending);
            self.parse(&document, model, false)?
        };
        Ok(Part::Final {
            body,
            units: self.usage.ok_or(Error::Truncated)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_terminal_and_complete_meter_are_required() {
        let data = concat!(
            "data: ",
            r#"{"id":"1","object":"chat.completion.chunk","model":"m","created":0,"choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":10,"completion_tokens":8,"total_tokens":18}}"#,
            "\n\n"
        );
        for ending in [
            "",
            "data: [DONE]\n",
            "data: [DONE]\n\ndata: [DONE]\n\n",
            "data: [DONE]\n\n",
        ] {
            let mut decoder = ResponseDecoder::default();
            let parsed = format!("{data}{ending}")
                .as_bytes()
                .chunks(1)
                .try_for_each(|b| decoder.push(b, "m", true).map(|_| ()));
            let result = parsed.and_then(|_| decoder.finish("m", true));
            assert_eq!(
                matches!(
                    result,
                    Ok(Part::Final {
                        units: inference::chat::Usage {
                            cache_written: None,
                            cached_input: None,
                            tier: None,
                            total: 18,
                            input: Some(10)
                        },
                        ..
                    })
                ),
                ending == "data: [DONE]\n\n"
            );
        }
    }

    #[test]
    fn segments_preserve_source_and_monotone_cumulative_usage() {
        let frame = |id, prompt: u32, total: u32, tier: &str, cached: u32| {
            let data = serde_json::json!({
                "id":id, "object":"chat.completion.chunk", "model":"m", "created":0, "service_tier":tier,
                "choices":[{"index":0,"delta":{},"finish_reason":"length"}],
                "usage":{"prompt_tokens_details":{"cached_tokens":cached},"prompt_tokens":prompt,"completion_tokens":total-prompt,"total_tokens":total}
            });
            format!("data: {data}\n\ndata: [DONE]\n\n")
        };
        assert!(
            ResponseDecoder::default()
                .push(frame("a", 10, 18, "flex", 11).as_bytes(), "m", true)
                .is_err()
        );
        for (id, prompt, total, tier, cached) in [
            ("a", 10, 18, "flex", 4),
            ("a", 11, 20, "flex", 4),
            ("a", 10, 37, "flex", 4),
            ("b", 10, 20, "flex", 4),
            ("a", 10, 20, "default", 4),
            ("a", 10, 20, "unknown", 4),
            ("a", 10, 20, "flex", 3),
        ] {
            let mut decoder = ResponseDecoder::default();
            decoder
                .push(frame("a", 10, 18, "flex", 4).as_bytes(), "m", true)
                .unwrap();
            assert!(decoder.checkpoint(41, 30).is_err());
            assert!(matches!(
                decoder.checkpoint(36, 30),
                Ok(Part::Checkpoint {
                    units: inference::chat::Usage {
                        cache_written: None,
                        cached_input: Some(4),
                        tier: Some(ServiceTier::Flex),
                        total: 18,
                        input: Some(10)
                    },
                    ..
                })
            ));
            assert!(
                decoder
                    .push(frame(id, prompt, total, tier, cached).as_bytes(), "m", true)
                    .is_err()
            );
        }
    }

    #[test]
    fn indexed_arguments_are_bounded_to_declared_functions() {
        use serde_json::json;
        let tool = serde_json::from_value(json!({"type":"function","function":{
            "name":"lookup","parameters":{"type":"object","properties":{"x":{"type":"string"}},
            "required":["x"],"additionalProperties":false}}}))
        .unwrap();
        let head = json!({"index":0,"id":"one","type":"function","function":{"name":"lookup","arguments":"{\"x\":"}});
        for (index, tail, valid) in [
            (0, "\"甲\"}", true),
            (1, "\"甲\"}", false),
            (0, "1}", false),
            (0, "", false),
        ] {
            let mut decoder = ResponseDecoder::new(Format::Chat, 1, std::slice::from_ref(&tool));
            let mut data = String::new();
            for (delta, finish) in [
                (json!({"tool_calls":[head]}), None),
                (
                    json!({"tool_calls":[{"index":index,"function":{"arguments":tail}}]}),
                    None,
                ),
                (json!({}), Some("tool_calls")),
            ] {
                let mut event = json!({"model":"m","object":"chat.completion.chunk","id":"one","created":1,
                    "choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
                if finish.is_some() {
                    event["usage"] =
                        json!({"prompt_tokens":1,"completion_tokens":1,"total_tokens":2});
                }
                data.push_str(&format!("data: {event}\n\n"));
            }
            data.push_str("data: [DONE]\n\n");
            let result = data
                .as_bytes()
                .chunks(1)
                .try_for_each(|part| decoder.push(part, "m", true).map(|_| ()))
                .and_then(|_| decoder.finish("m", true));
            assert_eq!(result.is_ok(), valid);
        }
    }

    #[test]
    fn interleaved_fragments_keep_parallel_call_ids_and_values() {
        use serde_json::{Value, json};
        let tool = serde_json::from_value(json!({"type":"function","function":{
            "name":"lookup","parameters":{"type":"object","properties":{"x":{"type":"string"}},
            "required":["x"],"additionalProperties":false}}}))
        .unwrap();
        let mut data = String::new();
        let start = |i| {
            json!({"index":i,"id":format!("call{i}"),"type":"function",
            "function":{"name":"lookup","arguments":"{\"x\":"}})
        };
        let tail = |i, v: &str| json!({"index":i,"function":{"arguments":format!("\"{v}\"}}")}});
        for (delta, finish) in [
            (json!({"tool_calls":[start(0),start(1)]}), None),
            (json!({"tool_calls":[tail(1,"乙"),tail(0,"甲")]}), None),
            (json!({}), Some("tool_calls")),
        ] {
            let mut event = json!({"model":"m","object":"chat.completion.chunk","id":"answer","created":1,
                "choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
            if finish.is_some() {
                event["usage"] = json!({"prompt_tokens":1,"completion_tokens":1,"total_tokens":2});
            }
            data.push_str(&format!("data: {event}\n\n"));
        }
        data.push_str("data: [DONE]\n\n");
        for format in [Format::Responses, Format::Messages, Format::Live] {
            let mut decoder = ResponseDecoder::new(format, 1, std::slice::from_ref(&tool));
            let mut bytes = Vec::new();
            for chunk in data.as_bytes().chunks(3) {
                for part in decoder.push(chunk, "m", true).unwrap() {
                    let Part::Data(frame) = part else { panic!() };
                    bytes.extend(frame);
                }
            }
            if format == Format::Live {
                assert!(bytes.is_empty());
            }
            let Part::Final { body, units } = decoder.finish("m", true).unwrap() else {
                panic!()
            };
            assert_eq!((units.total, units.input), (2, Some(1)));
            bytes.extend(body);
            let events: Vec<Value> = std::str::from_utf8(&bytes)
                .unwrap()
                .lines()
                .filter_map(|line| line.strip_prefix("data: "))
                .map(|s| serde_json::from_str(s).unwrap())
                .collect();
            for (index, expected) in ["甲", "乙"].iter().enumerate() {
                let (id, args) = match format {
                    Format::Responses => {
                        let item = &events.last().unwrap()["response"]["output"][index];
                        (
                            &item["call_id"],
                            serde_json::from_str(item["arguments"].as_str().unwrap()).unwrap(),
                        )
                    }
                    Format::Messages => {
                        let block = events
                            .iter()
                            .find(|e| e["type"] == "content_block_start" && e["index"] == index)
                            .unwrap();
                        let value: String = events
                            .iter()
                            .filter(|e| e["index"] == index)
                            .filter_map(|e| e["delta"]["partial_json"].as_str())
                            .collect();
                        (
                            &block["content_block"]["id"],
                            serde_json::from_str(&value).unwrap(),
                        )
                    }
                    Format::Live => {
                        let call = &events[0]["toolCall"]["functionCalls"][index];
                        (&call["id"], call["args"].clone())
                    }
                    Format::Chat => unreachable!(),
                };
                assert_eq!(*id, format!("call{index}"));
                assert_eq!(args, json!({"x":expected}));
            }
        }
    }
}
