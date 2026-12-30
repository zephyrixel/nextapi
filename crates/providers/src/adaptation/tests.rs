use super::*;
use crate::oauth::Config;
use serde_json::{Value, json};

fn validate(data: Value, deployment: Value) -> bool {
    let Ok(mut config) = serde_json::from_value::<Config>(data) else {
        return false;
    };
    compile(&mut config, &serde_json::from_value(deployment).unwrap()).is_ok()
}

#[test]
fn limits_are_intersections_and_never_expand_a_model() {
    let base = json!({"platform":"claude","direct":true,"resource_url":"http://127.0.0.1",
        "models":{"alias":{"upstream":"model","context_tokens":128,"operations":["messages"]}}});
    let mut cfg = base.clone();
    cfg["anthropic_beta"] = json!("history");
    assert!(validate(cfg.clone(), json!({})));
    cfg["adaptation"] = json!({"beta_policy":[]});
    assert!(!validate(cfg, json!({})));
    for settings in [
        json!({"protocol_version":"v1"}),
        json!({"protocol_version":"later"}),
        json!({"tool_mapping":"rename"}),
        json!({"reasoning_metadata":"ignore"}),
        json!({"continuation":"verified_parent"}),
        json!({"tls_profile":"missing"}),
        json!({"identity":"gemini_cli","client_version":"1"}),
        json!({"headers":{}}),
    ] {
        let mut cfg = base.clone();
        cfg["adaptation"] = settings;
        assert!(!validate(cfg, json!({})));
    }
    let mut cfg = base;
    cfg["adaptation"] = json!({"protocol_version":MESSAGES_VERSION,"beta_policy":["history"]});
    assert!(!validate(cfg.clone(), json!({"beta_policy":[]})));
    assert!(!validate(
        cfg.clone(),
        json!({"protocol_versions":["v1beta"]})
    ));
    for restrict in [
        json!({"operations":["chat"]}),
        json!({"beta_policy":["other"]}),
    ] {
        cfg["models"]["alias"]["adaptation"] = restrict;
        assert!(!validate(cfg.clone(), json!({})));
    }
    cfg["models"]["alias"]["adaptation"] = json!({"beta_policy":[]});
    assert!(validate(cfg.clone(), json!({})));
    cfg["models"] = json!({});
    cfg["platform"] = json!("google");
    assert!(!validate(cfg, json!({})));
}

#[test]
fn bounded_end_to_end_headers_only() {
    let mut headers = HeaderMap::new();
    let read = |h: &HeaderMap| Intent::read(h, "/v1/messages", false);
    headers.append("Anthropic-Beta", "tools, history".parse().unwrap());
    headers.append("anthropic-beta", "tools".parse().unwrap());
    assert_eq!(read(&headers).unwrap().betas.len(), 2);
    headers.insert("Connection", "keep-alive, ANTHROPIC-beta".parse().unwrap());
    assert!(!read(&headers).unwrap().requires_beta());
    headers.remove("connection");
    headers.append("anthropic-beta", "tools,,history".parse().unwrap());
    assert!(matches!(read(&headers), Err(AdaptationError::Invalid)));
    headers.clear();
    headers.append("Anthropic-Version", MESSAGES_VERSION.parse().unwrap());
    assert!(Intent::read(&headers, "/v1/chat/completions", false).is_err());
    headers.append("anthropic-version", MESSAGES_VERSION.parse().unwrap());
    assert!(read(&headers).is_err());
}

#[test]
fn profiles_are_disposable_and_never_mutate_the_frozen_body() {
    let mut cfg:Config=serde_json::from_value(json!({"platform":"openai","direct":true,
        "resource_url":"http://127.0.0.1","adaptation":{"identity":"codex","client_version":"1","fingerprint":"off"},
        "models":{"alias":{"upstream":"model","context_tokens":128}}})).unwrap();
    compile(&mut cfg, &Limits::default()).unwrap();
    let input: wire::chat::ResponsesRequest =
        serde_json::from_value(json!({"model":"alias","input":"hello"})).unwrap();
    let chat = input.into_chat().unwrap();
    let original = Bytes::from(wire::responses::request(&chat, "model").unwrap());
    let input = Input::Conversation(chat, Format::Responses);
    let protocol = Protocol::Responses;
    let model = &cfg.models["alias"];
    let intent = Intent {
        socket: true,
        session: Some(rand::random()),
        ..Default::default()
    };
    let plan = protocol
        .plan(
            RequestFacts {
                input: &input,
                intent: &intent,
                purpose: Purpose::Generate,
            },
            &model.policy,
        )
        .unwrap();
    let facts = AttemptFacts {
        call: CallId::try_from(1).unwrap(),
        scope: rand::random(),
    };
    let first = protocol.bind(&plan, &facts, &original).unwrap();
    assert!(!first.headers.contains_key("x-codex-installation-id"));
    assert!(protocol.bind(&plan, &facts, &Bytes::new()).is_err());
    let next = AttemptFacts {
        scope: rand::random(),
        ..facts
    };
    let retry = protocol.bind(&plan, &next, &original).unwrap();
    assert_ne!(first.headers["session_id"], retry.headers["session_id"]);
    assert!(
        serde_json::from_slice::<Value>(&original)
            .unwrap()
            .get("client_metadata")
            .is_none()
    );
}
