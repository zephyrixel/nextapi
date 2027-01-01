//! Local, opt-in history. Only validated provider output can supply signed blocks.
//! The quote check pins the provider account even if routing changes between turns.
use super::*;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compact {
    model: String,
    previous_response_id: String,
    #[serde(default)]
    input: Option<String>,
}

pub async fn compact(
    State(engine): State<crate::invoke::Inference>,
    State(gate): State<InvocationAccess>,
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
        engine,
        gate,
        headers,
        material,
        Input::Conversation(chat, Format::Responses),
    )
    .await
}
