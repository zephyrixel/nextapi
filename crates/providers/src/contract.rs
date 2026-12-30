use super::{
    connector::Protocol,
    oauth::{Config, Platform, Provider},
};
use serde_json::{Value, json};

fn config(platform: &str, mode: Option<&str>, op: &str) -> Config {
    let mut doc = json!({"platform":platform,"mode":mode,"resource_url":"http://127.0.0.1/catalog",
        "direct":true,"models":{"alias":{"upstream":"model","operations":[op],"context_tokens":8192}}});
    if platform == "bedrock" {
        doc["region"] = "us-west-2".into()
    }
    if platform == "antigravity" {
        doc["direct"] = false.into();
        doc["project"] = "project".into();
        doc["scope"] = "inference".into();
        doc["client_id"] = "client".into();
        doc["authorize_url"] = "http://127.0.0.1/authorize".into();
        doc["token_url"] = "http://127.0.0.1/token".into();
    }
    serde_json::from_value(doc).expect("configuration")
}

#[test]
fn only_authorized_operations_reach_the_configured_profile() {
    for (platform, mode, yes, no, path) in [
        (
            "kimi",
            Some("payg"),
            "messages",
            "images",
            "/anthropic/v1/messages",
        ),
        (
            "kimi",
            Some("coding"),
            "chat",
            "images",
            "/coding/v1/chat/completions",
        ),
        (
            "zhipu",
            Some("coding"),
            "chat",
            "responses",
            "/api/coding/paas/v4/chat/completions",
        ),
        (
            "zhipu",
            Some("payg"),
            "chat",
            "responses",
            "/api/paas/v4/chat/completions",
        ),
        (
            "minimax",
            Some("coding"),
            "messages",
            "images",
            "/anthropic/v1/messages",
        ),
        (
            "minimax",
            Some("payg"),
            "chat",
            "images",
            "/v1/chat/completions",
        ),
        ("deepseek", None, "responses", "images", "/responses"),
        (
            "opencode_go",
            Some("go"),
            "messages",
            "images",
            "/zen/go/v1/messages",
        ),
        (
            "opencode_go",
            Some("zen"),
            "responses",
            "images",
            "/zen/v1/responses",
        ),
        (
            "ollama_cloud",
            Some("legacy"),
            "messages",
            "images",
            "/v1/messages",
        ),
        (
            "ollama_cloud",
            Some("credits"),
            "chat",
            "images",
            "/v1/chat/completions",
        ),
        ("grok", None, "x_search", "messages", ""),
        ("bedrock", None, "messages", "chat", ""),
        ("antigravity", None, "generateContent", "x_search", ""),
    ] {
        let c = config(platform, mode, yes);
        assert!(Protocol::resolve(c.platform, no).is_none());
        if !path.is_empty() {
            assert_eq!(
                c.path(if yes == "chat" {
                    "chat/completions"
                } else {
                    yes
                }),
                path
            )
        }
        let p = Provider::new(c, "http://127.0.0.1/return".into(), true).expect("profile");
        assert!(p.route("alias", yes).is_some());
        assert!(p.route("model", yes).is_none() && p.route("alias", no).is_none());
    }
    assert!(
        config("zhipu", Some("zen"), "chat")
            .validate_profile()
            .is_err()
    );
    assert!(Protocol::resolve(Platform::Openai, "x_search").is_none());
}

#[test]
fn missing_expired_or_inconsistent_windows_are_never_balances() {
    let c = config("zhipu", Some("coding"), "chat");
    for n in [Value::Null, json!(-1), json!(101), json!("NaN")] {
        assert!(
            crate::quota::parse(
                &c,
                &json!({"data":{"limits":[{"type":"TOKENS_LIMIT","percentage":n}]}})
            )
            .is_none()
        );
    }
    let sample = |at| json!({"data":{"limits":[{"type":"TOKENS_LIMIT","percentage":37,"nextResetTime":at}]}});
    assert!(crate::quota::parse(&c, &sample(1_i64)).is_none());
    assert_eq!(
        crate::quota::parse(&c, &sample(chrono::Utc::now().timestamp_millis() + 60000))
            .and_then(|q| q.remaining),
        Some(63)
    );
    let c = config("deepseek", None, "chat");
    let q = crate::quota::parse(
        &c,
        &json!({"balance_infos":[{"currency":"CNY","total_balance":"12.34"}]}),
    )
    .expect("balance");
    assert_eq!(
        (q.unit, q.amount.as_str(), q.remaining),
        ("CNY", "12.34", None)
    );
}

#[test]
fn tool_results_keep_the_invoking_function_and_id() {
    let body = json!({"messages":[
        {"role":"assistant","content":[{"type":"tool_use","name":"read","id":"one","input":{"name":"a"}}]},
        {"role":"user","content":[{"type":"tool_result","tool_use_id":"one","content":"b"}]}
    ]});
    let result = crate::antigravity::from_messages(&body).expect("tool result");
    let response = &result["contents"][1]["parts"][0]["functionResponse"];
    assert_eq!(response["name"], "read");
    assert_eq!(response["id"], "one");
    let mut wrong = body;
    wrong["messages"][1]["content"][0]["tool_use_id"] = "other".into();
    assert!(crate::antigravity::from_messages(&wrong).is_none());
}
