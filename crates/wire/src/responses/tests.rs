use super::*;
use crate::chat::ResponsesRequest;
use serde_json::{Value, json};

#[test]
fn native_history_replays_calls_not_provider_handles() {
    let input: ResponsesRequest = serde_json::from_value(json!({
        "model":"public", "stream":true, "instructions":"be brief", "store":false,
        "tools":[{"type":"function","name":"read","parameters":{"type":"object",
            "properties":{},"additionalProperties":false}}],
        "input":[{"role":"user","content":"read it"},
            {"type":"function_call","id":"old","status":"completed","call_id":"a","name":"read","arguments":"{}"},
            {"type":"function_call_output","call_id":"a","output":"ok"}],
        "max_output_tokens":32
    })).unwrap();
    let input = input.into_chat().unwrap();
    assert!(input.valid());
    let body: Value = serde_json::from_slice(&request(&input, "upstream").unwrap()).unwrap();
    assert_eq!(body["model"], "upstream");
    assert_eq!(body["instructions"], "be brief");
    assert_eq!(body["max_output_tokens"], 32);
    assert_eq!(body["tools"][0]["name"], "read");
    assert_eq!(
        body["input"][1],
        json!({"type":"function_call","name":"read","call_id":"a","arguments":"{}"})
    );
    assert_eq!(body["input"][2]["call_id"], "a");
    assert!(body.get("messages").is_none());
}

#[test]
fn interleaved_tools_require_contiguous_events_and_matching_final_snapshot() {
    let tools: Vec<Tool> = serde_json::from_value(json!([{"type":"function","function":{
        "name":"read-file","parameters":{"type":"object","properties":{},"additionalProperties":false}
    }}]))
    .unwrap();
    let start = json!({"object":"response","id":"source","created_at":1,"model":"upstream","status":"in_progress","output":[]});
    let mut frames = vec![json!({"type":"response.created","response":start})];
    let mut output = vec![];
    for index in 0..2 {
        let mut item = json!({"type":"function_call","id":format!("item{index}"),"call_id":index.to_string(),
            "name":"read_file","arguments":"","status":"in_progress"});
        frames.push(json!({"type":"response.output_item.added","item":item,"output_index":index}));
        item["arguments"] = json!("{}");
        item["status"] = json!("completed");
        output.push(item);
    }
    for (index, item) in output.iter().enumerate().rev() {
        frames.push(json!({"type":"response.function_call_arguments.delta","item_id":item["id"],"output_index":index,"delta":"{}"}));
        frames.push(json!({"type":"response.function_call_arguments.done","item_id":item["id"],"output_index":index,"arguments":"{}"}));
        frames.push(json!({"type":"response.output_item.done","output_index":index,"item":item}));
    }
    let mut end = start;
    end["status"] = json!("completed");
    end["output"] = json!(output);
    end["usage"] = json!({"input_tokens":3,"output_tokens":2,"total_tokens":5,"input_tokens_details":{"cached_tokens":1}});
    frames.push(json!({"type":"response.completed","response":end}));
    for (i, frame) in frames.iter_mut().enumerate() {
        frame["sequence_number"] = json!(i);
    }
    let parse = |frames: &[Value]| {
        let mut parser = Parser::new(17, &tools)
            .upstream("upstream")
            .tool_names(crate::adaptation::ToolNames::restricted(&tools)?);
        let mut visible = Vec::new();
        for frame in frames {
            for chunk in format!("data: {frame}\r\n\r\n").as_bytes().chunks(3) {
                visible.extend(parser.push(chunk, "public", true)?);
            }
        }
        assert_eq!(visible.len(), frames.len() - 1);
        parser.finish("public", true)
    };
    let Part::Final { units, body } = parse(&frames).unwrap() else {
        panic!()
    };
    assert_eq!(units.cached_input, Some(1));
    let body = String::from_utf8(body).unwrap();
    assert!(body.contains("17.0") && !body.contains("source") && !body.contains("upstream"));
    assert_eq!(body.matches("read-file").count(), 2);
    let mut document = Parser::new(17, &tools)
        .upstream("upstream")
        .tool_names(crate::adaptation::ToolNames::restricted(&tools).unwrap());
    document
        .push(
            frames[9]["response"].to_string().as_bytes(),
            "public",
            false,
        )
        .unwrap();
    let Part::Final { body: json, .. } = document.finish("public", false).unwrap() else {
        panic!()
    };
    assert_eq!(
        String::from_utf8(json)
            .unwrap()
            .matches("read-file")
            .count(),
        2
    );
    for (index, key, value) in [
        (1, "sequence_number", json!(3)),
        (3, "item_id", json!("item0")),
        (4, "arguments", json!("[]")),
        (6, "output_index", json!(1)),
        (9, "type", json!("response.failed")),
    ] {
        let mut invalid = frames.clone();
        invalid[index][key] = value;
        assert!(parse(&invalid).is_err());
    }
    frames[9]["response"]["output"][0]["name"] = json!("other");
    assert!(parse(&frames).is_err());
}

#[test]
fn incomplete_is_billable_only_with_consistent_evidence() {
    let mut body = json!({"object":"response","id":"source","created_at":1,"model":"public",
        "status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"output":[],
        "usage":{"input_tokens":4,"output_tokens":2,"total_tokens":6,"output_tokens_details":{"reasoning_tokens":2}}});
    let parse = |body: &Value| {
        let mut parser = Parser::new(7, &[]);
        parser.push(body.to_string().as_bytes(), "public", false)?;
        parser.finish("public", false)
    };
    assert!(matches!(
        parse(&body),
        Ok(Part::Final {
            units: Usage { total: 6, .. },
            ..
        })
    ));
    for (field, value) in [
        ("input_tokens_details", json!({"cached_tokens":5})),
        ("output_tokens_details", json!({"reasoning_tokens":3})),
        ("total_tokens", json!(7)),
        ("input_tokens", json!(u32::MAX)),
    ] {
        let mut invalid = body.clone();
        invalid["usage"][field] = value;
        assert!(parse(&invalid).is_err());
    }
    body["usage"] = Value::Null;
    assert!(parse(&body).is_err());
}
