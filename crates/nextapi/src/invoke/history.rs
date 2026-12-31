use super::*;
use serde_json::{Value, json};

pub(super) fn context(call: i64, operation: &str, upstream: &str) -> Vec<u8> {
    format!("history/{call}/{operation}/{upstream}").into_bytes()
}

impl Call {
    pub(super) fn capture(&self, account: core_types::AccountId, body: &[u8]) -> Result<()> {
        let Input::Conversation(chat, format) = &self.input else {
            return Ok(());
        };
        if !chat.native.retain {
            return Ok(());
        }
        let (mut items, upstream) = match self.target.for_account(account)? {
            Target::Remote { request, .. } => (
                request.history().ok_or(ErrorCode::Upstream)?,
                request.upstream(),
            ),
            #[cfg(feature = "fixtures")]
            Target::Fixture(_) => return Err(ErrorCode::Unsatisfied),
        };
        let mut result: Value = serde_json::from_slice(body).map_err(|_| ErrorCode::Upstream)?;
        match format {
            Format::Messages => {
                items.push(json!({"role":"assistant","content":result["content"].take()}))
            }
            Format::Responses => {
                if chat.native.compact {
                    items.clear();
                }
                let output = result["output"].as_array_mut().ok_or(ErrorCode::Upstream)?;
                for mut item in output.drain(..) {
                    let object = item.as_object_mut().ok_or(ErrorCode::Upstream)?;
                    object.remove("id");
                    object.remove("status");
                    items.push(item);
                }
            }
            _ => return Err(ErrorCode::Unsatisfied),
        }
        let raw = serde_json::to_vec(&items).map_err(|_| ErrorCode::Unavailable)?;
        if raw.len() > 1048576 - 28 {
            return Err(ErrorCode::Capacity);
        }
        let aad = context(
            self.plan.invocation().id.get(),
            self.input.operation(),
            upstream,
        );
        let sealed = self
            .app
            .integrations()
            .ok_or(ErrorCode::Unsatisfied)?
            .seal(&aad, raw)?;
        self.history.set(sealed).map_err(|_| ErrorCode::Conflict)
    }
}
