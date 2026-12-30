use crate::DecodeError as Error;
use inference::chat::{Chat, Message, ToolCall};
use serde_json::{Value, json};

/// Prefix items are restored from an authenticated local continuation.
pub fn count_request(input: &Chat, model: &str) -> Result<Value, Error> {
    let mut body = json!({"model":model});
    let mut history = input.native.prefix.clone();
    for message in &input.messages {
        match message {
            Message::Instructions { content } => body["instructions"] = json!(content),
            Message::System { .. } | Message::Developer { .. } | Message::User { .. } => {
                history.push(json!(message));
            }
            Message::Assistant {
                reasoning_content: Some(_),
                ..
            } => return Err(Error::Unsupported),
            Message::Assistant {
                reasoning_content: None,
                content,
                text_blocks,
                tool_calls,
            } => {
                if !text_blocks.is_empty() {
                    return Err(Error::Unsupported);
                }
                if let Some(text) = content {
                    history.push(json!({"role":"assistant","content":text}));
                }
                for ToolCall::Function { id, function } in tool_calls {
                    history.push(json!({"type":"function_call","call_id":id,
                        "name":function.name,"arguments":function.arguments}));
                }
            }
            Message::Tool {
                tool_call_id,
                content,
            } => {
                history.push(
                    json!({"type":"function_call_output","call_id":tool_call_id,"output":content}),
                );
            }
        }
    }
    body["input"] = Value::Array(history);
    if !input.tools.is_empty() {
        body["tools"] = Value::Array(
            input
                .tools
                .iter()
                .map(|tool| {
                    let mut definition = json!(tool.function());
                    definition["type"] = json!("function");
                    definition
                })
                .collect(),
        );
    }
    Ok(body)
}

pub fn request(input: &Chat, model: &str) -> Result<Vec<u8>, Error> {
    let mut body = count_request(input, model)?;
    if input.native.compact {
        return serde_json::to_vec(&body).map_err(|_| Error::Malformed);
    }
    if let Some(r) = &input.native.reasoning {
        body["reasoning"] = json!(r);
    }
    if input.native.retain {
        body["include"] = json!(["reasoning.encrypted_content"]);
    }
    body["store"] = json!(false);
    body["stream"] = json!(input.stream);
    if let Some(limit) = input.max_tokens {
        body["max_output_tokens"] = json!(limit);
    }
    if let Some(tier) = input.service_tier {
        body["service_tier"] = json!(tier);
    }
    serde_json::to_vec(&body).map_err(|_| Error::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_and_generation_keep_explicit_history_and_parallel_results() {
        let mut chat: Chat = serde_json::from_value(json!({
            "model":"alias","max_tokens":16,"stream":true,
            "tools":[{"type":"function","function":{"name":"look-up","parameters":{
                "type":"object","properties":{},"additionalProperties":false}}}],
            "messages":[
                {"role":"user","content":"ask"},
                {"role":"assistant","tool_calls":[
                    {"type":"function","id":"left","function":{"name":"look-up","arguments":"{}"}},
                    {"type":"function","id":"right","function":{"name":"look-up","arguments":"{}"}}]},
                {"role":"tool","tool_call_id":"right","content":"second"},
                {"role":"tool","tool_call_id":"left","content":"first"}]
        })).unwrap();
        chat.messages.insert(
            0,
            Message::Instructions {
                content: "keep".into(),
            },
        );
        chat.native
            .prefix
            .push(json!({"role":"user","content":"earlier"}));
        assert!(chat.valid());
        let count = count_request(&chat, "target").unwrap();
        let mut generate: Value =
            serde_json::from_slice(&request(&chat, "target").unwrap()).unwrap();
        for key in ["store", "stream", "max_output_tokens"] {
            generate.as_object_mut().unwrap().remove(key).unwrap();
        }
        assert_eq!(count, generate);
        assert_eq!(count["instructions"], "keep");
        assert_eq!(count["input"][0]["content"], "earlier");
        assert_eq!(count["input"][4]["call_id"], "right");
        assert_eq!(count["input"][5]["output"], "first");
        let last = chat.messages.pop().unwrap();
        assert!(!chat.valid());
        chat.messages.push(Message::Tool {
            tool_call_id: "right".into(),
            content: "dup".into(),
        });
        assert!(!chat.valid());
        chat.messages = vec![last];
        assert!(!chat.valid());
    }
}
