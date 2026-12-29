//! Render only validated provider facts. The caller withholds the terminal
//! bytes until EOF, trusted usage and the customer settlement all agree.
use super::{Error, Reply};
use crate::chat::Format;
use crate::chat::calls::Call;
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct Renderer {
    pub format: Format,
    pub call: i64,
    pub sequence: u64,
    pub text: String,
    pub limited: bool,
}

impl Renderer {
    fn event(&mut self, out: &mut Vec<u8>, name: &str, mut body: Value) -> Result<(), Error> {
        body["type"] = json!(name);
        if self.format == Format::Responses {
            body["sequence_number"] = json!(self.sequence);
        }
        self.sequence += 1;
        out.extend_from_slice(format!("event: {name}\ndata: ").as_bytes());
        serde_json::to_writer(&mut *out, &body).map_err(|_| Error::Malformed)?;
        out.extend_from_slice(b"\n\n");
        Ok(())
    }

    pub fn render(&mut self, r: &Reply, stream: bool) -> Result<Vec<u8>, Error> {
        if self.format == Format::Chat {
            let mut out = if stream {
                b"data: ".to_vec()
            } else {
                Vec::new()
            };
            serde_json::to_writer(&mut out, r).map_err(|_| Error::Malformed)?;
            if stream {
                out.extend_from_slice(b"\n\n")
            }
            return Ok(out);
        }
        let choice = r.choices.first();
        let chunk = choice
            .and_then(|c| c.message.as_ref().or(c.delta.as_ref()))
            .and_then(|m| m.content.as_deref())
            .unwrap_or_default();
        if choice.is_some_and(|c| c.finish_reason.as_deref() == Some("length")) {
            self.limited = true
        }
        if self.format == Format::Live {
            let mut out = Vec::new();
            if !chunk.is_empty() {
                let value = json!({"serverContent":{"modelTurn":{"role":"model","parts":[{"text":chunk}]}}});
                out.extend(format!("data: {value}\n\n").as_bytes());
            }
            if let Some(u) = &r.usage {
                let value = json!({"serverContent":{"turnComplete":true,
                    "turnCompleteReason":if self.limited {"MAX_TOKENS"} else {"STOP"}},
                    "usageMetadata":{"promptTokenCount":u.prompt_tokens,"responseTokenCount":u.completion_tokens,"totalTokenCount":u.total_tokens}});
                out.extend(format!("data: {value}\n\n").as_bytes());
            }
            return Ok(out);
        }
        self.text.push_str(chunk);
        let id = self.call.to_string();
        let mut out = Vec::new();
        if self.format == Format::Messages {
            let mut message = json!({"type":"message","role":"assistant","model":r.model,"id":id,
                "content":[],"stop_reason":null,"stop_sequence":null});
            if stream {
                if self.sequence == 0 {
                    self.event(&mut out, "message_start", json!({"message":message}))?;
                    self.event(
                        &mut out,
                        "content_block_start",
                        json!({"index":0,"content_block":{"type":"text","text":""}}),
                    )?;
                }
                if !chunk.is_empty() {
                    self.event(
                        &mut out,
                        "content_block_delta",
                        json!({"index":0,"delta":{"type":"text_delta","text":chunk}}),
                    )?;
                }
            }
            if let Some(u) = &r.usage {
                let reason = if self.limited {
                    "max_tokens"
                } else {
                    "end_turn"
                };
                let usage =
                    json!({"input_tokens":u.prompt_tokens,"output_tokens":u.completion_tokens});
                if stream {
                    self.event(&mut out, "content_block_stop", json!({"index":0}))?;
                    self.event(
                        &mut out,
                        "message_delta",
                        json!({"delta":{"stop_reason":reason,"stop_sequence":null},"usage":usage}),
                    )?;
                    self.event(&mut out, "message_stop", json!({}))?;
                } else {
                    message["content"] = json!([{"type":"text","text":self.text}]);
                    message["usage"] = usage;
                    message["stop_reason"] = json!(reason);
                    return serde_json::to_vec(&message).map_err(|_| Error::Malformed);
                }
            }
        } else {
            let item_id = format!("{id}.0");
            let mut response = json!({"id":id,"object":"response","model":r.model,"created_at":r.created,
                "status":"in_progress","output":[],"error":null,"incomplete_details":null});
            let mut item = json!({"type":"message","id":item_id,"role":"assistant","status":"in_progress","content":[]});
            let mut part = json!({"type":"output_text","text":"","annotations":[]});
            let mut location = json!({"output_index":0,"item_id":item_id,"content_index":0});
            if stream {
                if self.sequence == 0 {
                    self.event(&mut out, "response.created", json!({"response":response}))?;
                    self.event(
                        &mut out,
                        "response.in_progress",
                        json!({"response":response}),
                    )?;
                    self.event(
                        &mut out,
                        "response.output_item.added",
                        json!({"output_index":0,"item":item}),
                    )?;
                    location["part"] = part.clone();
                    self.event(&mut out, "response.content_part.added", location.clone())?;
                    location
                        .as_object_mut()
                        .ok_or(Error::Malformed)?
                        .remove("part");
                }
                if !chunk.is_empty() {
                    let mut delta = location.clone();
                    delta["delta"] = json!(chunk);
                    self.event(&mut out, "response.output_text.delta", delta)?;
                }
            }
            if let Some(u) = &r.usage {
                part["text"] = json!(self.text);
                let status = if self.limited {
                    "incomplete"
                } else {
                    "completed"
                };
                item["status"] = json!(status);
                item["content"] = json!([part]);
                response["status"] = json!(status);
                response["output"] = json!([item]);
                response["usage"] = json!({"input_tokens":u.prompt_tokens,"output_tokens":u.completion_tokens,"total_tokens":u.total_tokens});
                if self.limited {
                    response["incomplete_details"] = json!({"reason":"max_output_tokens"})
                }
                if !stream {
                    return serde_json::to_vec(&response).map_err(|_| Error::Malformed);
                }
                let mut text = location.clone();
                text["text"] = json!(self.text);
                self.event(&mut out, "response.output_text.done", text)?;
                location["part"] = part;
                self.event(&mut out, "response.content_part.done", location)?;
                self.event(
                    &mut out,
                    "response.output_item.done",
                    json!({"output_index":0,"item":item}),
                )?;
                self.event(
                    &mut out,
                    &format!("response.{status}"),
                    json!({"response":response}),
                )?;
            }
        }
        Ok(out)
    }
}

impl Renderer {
    pub(super) fn functions(
        &mut self,
        r: &Reply,
        stream: bool,
        calls: &[Call],
    ) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        if self.format == Format::Live {
            // Live has no partial argument event. Release only validated
            // objects together with the withheld, metered turn completion.
            if r.usage.is_some() {
                let mut functions = Vec::new();
                for call in calls {
                    let args: Value =
                        serde_json::from_str(&call.arguments).map_err(|_| Error::Malformed)?;
                    functions.push(json!({"id":call.id,"name":call.name,"args":args}));
                }
                let value = json!({"toolCall":{"functionCalls":functions}});
                out.extend(format!("data: {value}\n\n").as_bytes());
                out.extend(self.render(r, stream)?);
            }
            return Ok(out);
        }

        let id = self.call.to_string();
        let deltas = r
            .choices
            .first()
            .and_then(|c| c.delta.as_ref())
            .map(|d| d.tool_calls.as_slice())
            .unwrap_or_default();
        let usage = r
            .usage
            .as_ref()
            .map(|u| json!({"input_tokens":u.prompt_tokens,"output_tokens":u.completion_tokens}));
        if self.format == Format::Messages {
            let mut message = json!({"type":"message","role":"assistant","model":r.model,"id":id,
                "content":[],"stop_reason":null,"stop_sequence":null});
            let block =
                |call: &Call| json!({"type":"tool_use","id":call.id,"name":call.name,"input":{}});
            if !stream {
                let mut content = Vec::new();
                for call in calls {
                    let mut item = block(call);
                    item["input"] =
                        serde_json::from_str(&call.arguments).map_err(|_| Error::Malformed)?;
                    content.push(item);
                }
                message["content"] = Value::Array(content);
                message["stop_reason"] = json!("tool_use");
                message["usage"] = json!(usage);
                return serde_json::to_vec(&message).map_err(|_| Error::Malformed);
            }
            // Messages blocks cannot overlap. Stream the first, then drain
            // the remaining bounded arguments in declaration-of-call order.
            if self.sequence == 0 {
                self.event(&mut out, "message_start", json!({"message":message}))?;
                self.event(
                    &mut out,
                    "content_block_start",
                    json!({"index":0,"content_block":block(&calls[0])}),
                )?;
            }
            for part in deltas.iter().filter(|d| d.index == Some(0)) {
                self.argument(&mut out, 0, &part.function.arguments)?;
            }
            if let Some(usage) = usage {
                self.event(&mut out, "content_block_stop", json!({"index":0}))?;
                for (index, call) in calls.iter().enumerate().skip(1) {
                    self.event(
                        &mut out,
                        "content_block_start",
                        json!({"index":index,"content_block":block(call)}),
                    )?;
                    self.argument(&mut out, index, &call.arguments)?;
                    self.event(&mut out, "content_block_stop", json!({"index":index}))?;
                }
                self.event(
                    &mut out,
                    "message_delta",
                    json!({"delta":{"stop_reason":"tool_use","stop_sequence":null},"usage":usage}),
                )?;
                self.event(&mut out, "message_stop", json!({}))?;
            }
        } else {
            let mut response = json!({"id":id,"object":"response","model":r.model,"created_at":r.created,
                "status":"in_progress","output":[],"error":null,"incomplete_details":null});
            let item = |index: usize, call: &Call| {
                json!({"type":"function_call","id":format!("{id}.{index}"),
                "call_id":call.id,"name":call.name,"arguments":"","status":"in_progress"})
            };
            if stream && self.sequence == 0 {
                self.event(&mut out, "response.created", json!({"response":response}))?;
                self.event(
                    &mut out,
                    "response.in_progress",
                    json!({"response":response}),
                )?;
            }
            for part in deltas {
                let index = part.index.ok_or(Error::EventOrder)?;
                if part.id.is_some() {
                    self.event(
                        &mut out,
                        "response.output_item.added",
                        json!({"output_index":index,"item":item(index,&calls[index])}),
                    )?;
                }
                if !part.function.arguments.is_empty() {
                    self.event(&mut out, "response.function_call_arguments.delta",
                        json!({"item_id":format!("{id}.{index}"),"output_index":index,"delta":part.function.arguments}))?;
                }
            }
            if let Some(usage) = usage {
                let mut output = Vec::new();
                for (index, call) in calls.iter().enumerate() {
                    let mut value = item(index, call);
                    value["arguments"] = json!(call.arguments);
                    value["status"] = json!("completed");
                    if stream {
                        self.event(&mut out, "response.function_call_arguments.done",
                            json!({"item_id":value["id"],"output_index":index,"arguments":call.arguments}))?;
                        self.event(
                            &mut out,
                            "response.output_item.done",
                            json!({"output_index":index,"item":value}),
                        )?;
                    }
                    output.push(value);
                }
                response["output"] = Value::Array(output);
                response["status"] = json!("completed");
                response["usage"] = usage;
                if !stream {
                    return serde_json::to_vec(&response).map_err(|_| Error::Malformed);
                }
                self.event(&mut out, "response.completed", json!({"response":response}))?;
            }
        }
        Ok(out)
    }

    fn argument(&mut self, out: &mut Vec<u8>, index: usize, partial: &str) -> Result<(), Error> {
        if !partial.is_empty() {
            self.event(
                out,
                "content_block_delta",
                json!({"index":index,"delta":{"type":"input_json_delta","partial_json":partial}}),
            )?;
        }
        Ok(())
    }
}
