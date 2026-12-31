use super::common::*;
pub use crate::moderation::provider_refusal;
use base64::{Engine, engine::general_purpose::STANDARD};
use gateway::chat::Invocation;
use wire::native::Input;

pub enum Material<'a> {
    Prompt(&'a Input),
    Media(&'a str, Option<&'a [u8]>),
}
impl Material<'_> {
    fn extract(&self, recent: usize) -> (String, Option<String>) {
        match self {
            Self::Prompt(Input::Conversation(c, _)) => {
                let start = if recent == 0 {
                    0
                } else {
                    c.messages
                        .iter()
                        .enumerate()
                        .rev()
                        .filter(|(_, m)| matches!(m, ::inference::chat::Message::User { .. }))
                        .nth(recent - 1)
                        .map_or(0, |(i, _)| i)
                };
                (
                    c.messages[start..]
                        .iter()
                        .filter_map(|m| m.content())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    None,
                )
            }
            Self::Prompt(Input::Action(action)) => {
                let body = &action.body;
                if action.kind == wire::native::action::Kind::SystemOne {
                    return (body.to_string(), None);
                }
                let mut texts: Vec<_> = [
                    "query",
                    "input",
                    "text",
                    "prompt",
                    "instructions",
                    "system_instruction",
                ]
                .iter()
                .filter_map(|key| body[*key].as_str())
                .collect();
                for content in body["contents"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .chain(body.get("systemInstruction"))
                {
                    if let Some(parts) = content["parts"].as_array() {
                        texts.extend(parts.iter().filter_map(|p| p["text"].as_str()));
                    }
                }
                (texts.join("\n"), None)
            }
            Self::Prompt(Input::Embeddings(e)) => (e.texts().join("\n"), None),
            Self::Prompt(Input::Generate { body, .. }) => (body.prompt_text(recent), None),
            Self::Media(prompt, source) => (
                prompt.to_string(),
                source.map(|s| format!("data:image/png;base64,{}", STANDARD.encode(s))),
            ),
        }
    }
}
pub async fn inspect(
    app: &Services,
    i: &Invocation,
    session: Option<&[u8]>,
    account: Option<i64>,
    material: Material<'_>,
) -> Result<()> {
    crate::moderation::inspect(app, i, session, account, |recent| material.extract(recent)).await
}
