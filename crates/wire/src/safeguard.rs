//! Recognize structured service refusals without inspecting generated content.
use crate::DecodeError;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

// Serde buffers the input once for an untagged enum. The protocol still sees
// the original map entries, including duplicate fields that a Value would lose.
#[derive(Deserialize)]
#[serde(untagged)]
enum Reply<T> {
    Refused(Refusal),
    Body(T),
}

pub(crate) fn reply<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, DecodeError> {
    match serde_json::from_slice(bytes).map_err(|_| DecodeError::Malformed)? {
        Reply::Refused(_) => Err(DecodeError::Refused),
        Reply::Body(body) => Ok(body),
    }
}

pub fn rejected(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Refusal>(bytes).is_ok()
}

#[derive(Deserialize)]
#[serde(try_from = "Notice")]
struct Refusal;

#[derive(Deserialize)]
struct Notice {
    #[serde(alias = "stopReason")]
    stop_reason: Option<String>,
    delta: Option<Value>,
    error: Option<Value>,
    code: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    message: Option<String>,
}

impl TryFrom<Notice> for Refusal {
    type Error = &'static str;

    fn try_from(v: Notice) -> Result<Self, Self::Error> {
        let stop = v
            .stop_reason
            .as_deref()
            .or_else(|| v.delta.as_ref()?["stop_reason"].as_str());
        let (code, message) = match &v.error {
            Some(e) => (
                e["code"].as_str().or_else(|| e["type"].as_str()),
                e["message"].as_str(),
            ),
            None => (
                v.code.as_deref().or(v.kind.as_deref()),
                v.message.as_deref(),
            ),
        };
        if matches!(
            stop,
            Some("refusal" | "guardrail_intervened" | "content_filtered")
        ) || matches!(
            code,
            Some(
                "content_policy_violation"
                    | "content_filtered"
                    | "guardrail_intervened"
                    | "content_filter"
            )
        ) || message.is_some_and(blocked)
        {
            Ok(Self)
        } else {
            Err("no refusal")
        }
    }
}

fn blocked(message: &str) -> bool {
    let message = message.to_lowercase();
    ![
        "organization has been disabled",
        "credit balance",
        "identity verification",
        "invalid tool",
        "model_not_found",
        "unrecognized request argument",
    ]
    .iter()
    .any(|s| message.contains(s))
        && [
            "-related safeguards",
            "safeguards flagged this",
            "reasoning_extraction safeguards",
            "frontier_llm safeguards",
            "anthropic's usage policy",
            "anthropic's acceptable use policy",
            "blocked by content filtering policy",
            "guardrail intervened",
            "content policy violation",
        ]
        .iter()
        .any(|s| message.contains(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structured_only() {
        assert!(matches!(
            reply::<Value>(br#"{"delta":{"stop_reason":"refusal"}}"#),
            Err(DecodeError::Refused)
        ));
        assert!(!rejected(br#"{"delta":{"text":"guardrail_intervened"}}"#));
        assert!(!rejected(
            br#"{"error":{"message":"invalid tool: cyber-related safeguards"}}"#
        ));
        assert!(rejected(br#"{"stopReason":"guardrail_intervened"}"#));
    }
}
