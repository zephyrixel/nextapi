use crate::chat::Format;
use serde_json::{Value, json};

pub enum Error {
    Unsupported,
    InvalidResponse,
}

pub fn append(
    format: Format,
    compact: bool,
    mut items: Vec<Value>,
    body: &[u8],
) -> Result<Vec<u8>, Error> {
    let mut result: Value = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse)?;
    match format {
        Format::Messages => {
            items.push(json!({"role":"assistant","content":result["content"].take()}));
        }
        Format::Responses => {
            if compact {
                items.clear();
            }
            let output = result["output"]
                .as_array_mut()
                .ok_or(Error::InvalidResponse)?;
            for mut item in output.drain(..) {
                let object = item.as_object_mut().ok_or(Error::InvalidResponse)?;
                object.remove("id");
                object.remove("status");
                items.push(item);
            }
        }
        _ => return Err(Error::Unsupported),
    }
    serde_json::to_vec(&items).map_err(|_| Error::InvalidResponse)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compact {
    model: String,
    pub previous_response_id: String,
    input: Option<String>,
}

impl Compact {
    pub fn input(self, previous: i64) -> crate::native::Input {
        use inference::chat::{Chat, Message};

        crate::native::Input::Conversation(
            Chat {
                model: self.model,
                messages: self
                    .input
                    .into_iter()
                    .map(|content| Message::User { content })
                    .collect(),
                native: inference::chat::native::Native {
                    previous: Some(previous),
                    compact: true,
                    retain: true,
                    ..Default::default()
                },
                service_tier: None,
                tools: Vec::new(),
                stream: false,
                max_tokens: None,
            },
            Format::Responses,
        )
    }
}

pub fn restore(encoded: &[u8]) -> Result<Vec<Value>, serde_json::Error> {
    serde_json::from_slice(encoded)
}
