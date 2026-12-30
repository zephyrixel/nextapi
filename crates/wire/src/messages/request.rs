use crate::DecodeError as Error;
use inference::chat::{Chat, Message, ToolCall};
use serde_json::{Value, json};

/// Keep parallel tool results together in one user turn.
pub fn request(input: &Chat) -> Result<Vec<u8>, Error> {
    request_for(input, &input.model)
}

pub fn request_for(input: &Chat, model: &str) -> Result<Vec<u8>, Error> {
    let mut body = count_request(input, model)?;
    body["stream"] = json!(input.stream);
    body["max_tokens"] = json!(input.max_tokens.ok_or(Error::Malformed)?);
    serde_json::to_vec(&body).map_err(|_| Error::Malformed)
}

pub fn count_request(input: &Chat, model: &str) -> Result<Value, Error> {
    let mut history = input.messages.iter().peekable();
    let mut body = json!({"model":model});
    if let Some(Message::System { content }) = history.peek() {
        body["system"] = json!(content);
        history.next();
    }
    if !input.tools.is_empty() {
        body["tools"] = Value::Array(
            input
                .tools
                .iter()
                .map(|tool| {
                    let f = tool.function();
                    let mut definition = json!({"name":f.name,"input_schema":f.parameters});
                    if let Some(description) = &f.description {
                        definition["description"] = json!(description);
                    }
                    definition
                })
                .collect(),
        );
    }
    if let Some(config) = &input.native.thinking {
        body["thinking"] = json!(config);
    }
    if let Some(cache) = &input.native.cache {
        body["cache_control"] = json!(cache);
    }
    for (index, cache) in &input.native.tool_cache {
        let tool = body
            .get_mut("tools")
            .and_then(|t| t.get_mut(*index))
            .ok_or(Error::Malformed)?;
        tool["cache_control"] = json!(cache);
    }
    let mut messages = input.native.prefix.clone();
    while let Some(message) = history.next() {
        match message {
            Message::User { .. } => messages.push(json!(message)),
            Message::Assistant {
                reasoning_content: None,
                content,
                text_blocks,
                tool_calls,
            } => {
                let mut blocks = Vec::new();
                if let Some(text) = content
                    && text_blocks.is_empty()
                {
                    blocks.push(json!({"type":"text","text":text}));
                }
                let mut texts = text_blocks.iter().peekable();
                for index in 0..=tool_calls.len() {
                    while let Some(block) = texts.next_if(|b| b.after_calls == index) {
                        let text = content
                            .as_deref()
                            .and_then(|s| s.get(block.range.clone()))
                            .ok_or(Error::Malformed)?;
                        blocks.push(json!({"type":"text","text":text}));
                    }
                    if let Some(ToolCall::Function { id, function }) = tool_calls.get(index) {
                        let args: Value = serde_json::from_str(&function.arguments)
                            .map_err(|_| Error::InvalidTool)?;
                        blocks.push(
                            json!({"type":"tool_use","id":id,"name":function.name,"input":args}),
                        );
                    }
                }
                if texts.next().is_some() {
                    return Err(Error::Malformed);
                }
                messages.push(json!({"role":"assistant","content":blocks}));
                if tool_calls.is_empty() {
                    continue;
                }
                let mut results = Vec::new();
                for _ in tool_calls {
                    let Some(Message::Tool {
                        tool_call_id,
                        content,
                    }) = history.next()
                    else {
                        return Err(Error::InvalidTool);
                    };
                    results.push(
                        json!({"type":"tool_result","tool_use_id":tool_call_id,"content":content}),
                    );
                }
                messages.push(json!({"role":"user","content":results}));
            }
            _ => return Err(Error::Unsupported),
        }
    }
    body["messages"] = Value::Array(messages);
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assistant_blocks_survive_history_in_both_directions() {
        let turns = json!([
            {"role":"user","content":"read"},
            {"role":"assistant","content":[
                {"type":"text","text":"始"},
                {"type":"tool_use","id":"a","name":"read","input":{"item":"one"}},
                {"type":"text","text":"中"},
                {"type":"text","text":"間"},
                {"type":"tool_use","id":"b","name":"read","input":{"item":"two"}},
                {"type":"text","text":"終"}
            ]},
            {"role":"user","content":[
                {"type":"tool_result","tool_use_id":"b","content":"two"},
                {"type":"tool_result","tool_use_id":"a","content":"one"}
            ]}
        ]);
        let req: crate::chat::MessagesRequest = serde_json::from_value(json!({
            "model":"m","max_tokens":12,"messages":turns,
            "tools":[{"name":"read","input_schema":{"type":"object","properties":{"item":{"type":"string"}},
            "required":["item"],"additionalProperties":false}}]
        })).unwrap();
        let chat = req.into_chat().unwrap();
        assert!(chat.valid());
        let body: Value = serde_json::from_slice(&request(&chat).unwrap()).unwrap();
        assert_eq!(body["messages"], turns);
    }
}
