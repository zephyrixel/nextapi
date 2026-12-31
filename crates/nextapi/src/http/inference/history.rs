//! Local, opt-in history. Only validated provider output can supply signed blocks.
//! The quote check pins the provider account even if routing changes between turns.
use super::*;
use core_types::CallId;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compact {
    model: String,
    previous_response_id: String,
    #[serde(default)]
    input: Option<String>,
}

pub async fn compact(
    State(app): State<Services>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Compact>,
) -> Result<Response> {
    let call = id(&body.previous_response_id)?;
    let mut chat: Chat = serde_json::from_value(json!({"model":body.model,"messages":[]}))
        .map_err(|_| ErrorCode::InvalidInput)?;
    if let Some(content) = body.input {
        chat.messages
            .push(::inference::chat::Message::User { content });
    }
    chat.native.previous = Some(call);
    chat.native.compact = true;
    chat.native.retain = true;
    run(
        app,
        headers,
        material,
        Input::Conversation(chat, Format::Responses),
    )
    .await
}

fn context(call: i64, operation: &str, upstream: &str) -> Vec<u8> {
    format!("history/{call}/{operation}/{upstream}").into_bytes()
}

// A previous call may have succeeded on a secondary pool. Select its
// account before opening history with the corresponding upstream model.
pub(super) fn pinned(input: &Input, previous: Option<i64>) -> Result<Option<CallId>> {
    if let Input::Conversation(chat, _) = input
        && let Some(call) = chat.native.previous
    {
        if previous.is_some_and(|id| id != call) {
            return Err(ErrorCode::InvalidInput);
        }
        return Ok(Some(call.try_into()?));
    }
    Ok(previous.map(CallId::try_from).transpose()?)
}

pub(super) async fn restore(
    app: &Services,
    i: &chat::Invocation,
    input: &mut Input,
    upstream: &str,
    resolved_model: &str,
) -> Result<()> {
    let operation = input.operation();
    let Input::Conversation(chat, _) = input else {
        return Ok(());
    };
    if chat.native.retain && (chat.stream || !chat.tools.is_empty()) {
        return Err(ErrorCode::InvalidInput);
    }
    if let Some(call) = chat.native.previous {
        let mut sealed = app.store.conversation(i, call, resolved_model).await?;
        let raw = app
            .integrations()
            .ok_or(ErrorCode::Unsatisfied)?
            .open(&context(call, operation, upstream), &mut sealed)
            .map_err(|_| ErrorCode::Unsatisfied)?;
        chat.native.prefix = serde_json::from_slice(raw).map_err(|_| ErrorCode::Unavailable)?;
        if chat.native.prefix.is_empty()
            || (!chat.native.compact && chat.native.prefix.len() + chat.messages.len() > 128)
        {
            return Err(ErrorCode::InvalidInput);
        }
    }
    Ok(())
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
            Target::Pool(_) => return Err(ErrorCode::Unsatisfied),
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
