//! Default simulator is a separate, loopback-only HTTP endpoint.
use axum::{
    Json, Router,
    response::{IntoResponse, Response},
    routing::post,
};
use inference::chat::{Chat, Message, Parameters};
use serde_json::{Value, json};

pub fn control_notice(method: axum::routing::MethodRouter) -> Router {
    Router::new().route("/orders/{id}/notice", method)
}

pub fn payment_notice(method: axum::routing::MethodRouter) -> Router {
    Router::new().route(
        "/payments/simulated/notify",
        method.layer(axum::extract::DefaultBodyLimit::max(2048)),
    )
}

pub async fn model() -> Result<std::net::SocketAddr, &'static str> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| "simulator unavailable")?;
    let address = listener.local_addr().map_err(|_| "simulator unavailable")?;
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            Router::new()
                .route("/v1/chat/completions", post(chat))
                .route("/compatible/v1/chat/completions", post(chat))
                .route("/compatible/v1/messages", post(messages)),
        )
        .await;
    });
    Ok(address)
}

// Both local protocols generate the same deterministic string arguments.
fn simulated_calls(input: &Chat) -> Vec<(String, &str, Value)> {
    if matches!(input.messages.last(), Some(Message::Tool { .. })) {
        return Vec::new();
    }
    input
        .tools
        .iter()
        .map(|tool| {
            let function = tool.function();
            let Parameters::Object { required, .. } = &function.parameters;
            let args = required
                .iter()
                .map(|name| (name.clone(), json!("sample")))
                .collect();
            (
                rand::random::<u64>().to_string(),
                function.name.as_str(),
                Value::Object(args),
            )
        })
        .collect()
}

async fn messages(Json(body): Json<wire::chat::MessagesRequest>) -> Response {
    use axum::http::StatusCode;
    let Some(input) = body.into_chat().filter(Chat::valid) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let calls = simulated_calls(&input);
    let reason = if calls.is_empty() {
        "end_turn"
    } else {
        "tool_use"
    };
    let mut message = json!({"type":"message","role":"assistant","id":rand::random::<u64>().to_string(),
        "model":input.model,"stop_reason":null,"stop_sequence":null,"content":[],
        "usage":{"input_tokens":10,"output_tokens":0}});
    let mut blocks = Vec::new();
    if calls.is_empty() {
        let parts: &[&str] = if matches!(input.messages.last(), Some(Message::Tool { .. })) {
            &["Simulation ", "complete."]
        } else {
            &["Simulation complete."]
        };
        blocks.extend(parts.iter().map(|text| json!({"type":"text","text":text})));
    } else {
        for (index, (id, name, args)) in calls.into_iter().enumerate() {
            let text = if index == 0 {
                "Checking."
            } else {
                "Also checking."
            };
            blocks.push(json!({"type":"text","text":text}));
            blocks.push(json!({"type":"tool_use","id":id,"name":name,"input":args}));
        }
    }
    if !input.stream {
        message["content"] = Value::Array(blocks);
        message["stop_reason"] = json!(reason);
        message["usage"]["output_tokens"] = json!(8);
        return Json(message).into_response();
    }
    let mut events = vec![json!({"type":"message_start","message":message})];
    for (index, mut block) in blocks.into_iter().enumerate() {
        let delta = if let Some(text) = block.get_mut("text") {
            json!({"type":"text_delta","text":std::mem::replace(text,json!(""))})
        } else {
            let args = std::mem::replace(&mut block["input"], json!({}));
            json!({"type":"input_json_delta","partial_json":args.to_string()})
        };
        events.extend([
            json!({"type":"content_block_start","index":index,"content_block":block}),
            json!({"type":"content_block_delta","index":index,"delta":delta}),
            json!({"type":"content_block_stop","index":index}),
        ]);
    }
    events.extend([
        json!({"type":"message_delta","delta":{"stop_reason":reason,"stop_sequence":null},"usage":{"output_tokens":8}}),
        json!({"type":"message_stop"}),
    ]);
    let body = events
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect::<String>();
    ([("content-type", "text/event-stream")], body).into_response()
}

async fn chat(Json(input): Json<Chat>) -> Response {
    let mut reply = json!({"id":rand::random::<u64>().to_string(),"model":input.model,"created":std::time::UNIX_EPOCH.elapsed().map_or(0, |time| time.as_secs())});
    if let Some(tier) = input.service_tier {
        reply["service_tier"] = json!(tier);
    }
    let usage = json!({"prompt_tokens":10,"prompt_tokens_details":{"cached_tokens":4},
        "completion_tokens":8,"total_tokens":18});
    let calls = simulated_calls(&input);
    let (text, reason) = if calls.is_empty() {
        (
            json!({"role":"assistant","content":"Simulation complete."}),
            "stop",
        )
    } else {
        let calls: Vec<_> = calls
            .into_iter()
            .enumerate()
            .map(|(index, (id, name, args))| {
                let mut call = json!({"id":id,"type":"function",
                "function":{"name":name,"arguments":args.to_string()}});
                if input.stream {
                    call["index"] = json!(index);
                }
                call
            })
            .collect();
        (json!({"role":"assistant","tool_calls":calls}), "tool_calls")
    };
    if !input.stream {
        reply["object"] = json!("chat.completion");
        reply["choices"] = json!([{"index":0,"message":text,"finish_reason":reason}]);
        reply["usage"] = usage;
        return Json(reply).into_response();
    }
    reply["object"] = json!("chat.completion.chunk");
    reply["choices"] = json!([{"index":0,"delta":text,"finish_reason":null}]);
    let first = format!("data: {reply}\n\n");
    reply["choices"] = json!([{"index":0,"delta":{},"finish_reason":reason}]);
    reply["usage"] = usage;
    (
        [("content-type", "text/event-stream")],
        format!("{first}data: {reply}\n\ndata: [DONE]\n\n"),
    )
        .into_response()
}
