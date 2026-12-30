//! Only examine structured service errors or stop reasons. Model output
//! that happens to discuss a refusal is ordinary user-visible content.
use serde_json::Value;
fn refusal(v: &Value) -> bool {
    let stop = v
        .get("stop_reason")
        .or_else(|| v.get("stopReason"))
        .or_else(|| v.pointer("/delta/stop_reason"));
    if stop
        .and_then(Value::as_str)
        .is_some_and(|s| matches!(s, "refusal" | "guardrail_intervened" | "content_filtered"))
    {
        return true;
    }
    let error = v.get("error").unwrap_or(v);
    let code = error["code"]
        .as_str()
        .or_else(|| error["type"].as_str())
        .unwrap_or("");
    if matches!(
        code,
        "content_policy_violation" | "content_filtered" | "guardrail_intervened" | "content_filter"
    ) {
        return true;
    }
    let Some(message) = error.get("message").and_then(Value::as_str) else {
        return false;
    };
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

pub(crate) fn rejected(data: &[u8]) -> bool {
    serde_json::from_slice(data).is_ok_and(|v: Value| refusal(&v))
}

#[derive(Default)]
pub(crate) struct Guardrail {
    line: Vec<u8>,
    overflow: bool,
}
impl Guardrail {
    pub fn push(&mut self, data: &[u8]) -> bool {
        for piece in data.split_inclusive(|b| *b == b'\n') {
            if self.line.len() + piece.len() > 65536 {
                self.overflow = true
            }
            if !self.overflow {
                self.line.extend_from_slice(piece)
            }
            if piece.ends_with(b"\n") {
                if !self.overflow
                    && rejected(self.line.strip_prefix(b"data:").unwrap_or(&self.line))
                {
                    return true;
                }
                self.line.clear();
                self.overflow = false;
            }
        }
        false
    }
    pub fn finish(&self) -> bool {
        !self.overflow && rejected(self.line.strip_prefix(b"data:").unwrap_or(&self.line))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structured_only_across_frames() {
        let mut guard = Guardrail::default();
        assert!(!guard.push(b"data: {\"delta\":{\"stop_re"));
        assert!(guard.push(b"ason\":\"refusal\"}}\n"));
        assert!(!rejected(br#"{"delta":{"text":"guardrail_intervened"}}"#));
        assert!(!rejected(
            br#"{"error":{"message":"invalid tool: cyber-related safeguards"}}"#
        ));
        assert!(rejected(br#"{"stopReason":"guardrail_intervened"}"#));
    }
}
