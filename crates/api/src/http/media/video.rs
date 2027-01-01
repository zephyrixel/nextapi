use crate::http::{error::Error, write::id};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub model: String,
    input: Vec<Turn>,
    pub max_output_tokens: Option<u32>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Turn {
    role: String,
    content: Vec<Input>,
}
#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    #[serde(rename = "input_text")]
    Text { text: String },
    #[serde(rename = "input_video")]
    Video { file_id: String },
    #[serde(rename = "input_file")]
    File { file_id: String },
}

impl Read {
    pub fn file_and_prompt(&self) -> Result<(i64, &str), Error> {
        let [turn] = self.input.as_slice() else {
            return Err(Error::InvalidInput);
        };
        if turn.role != "user" || turn.content.len() != 2 {
            return Err(Error::InvalidInput);
        }
        let mut file = None;
        let mut prompt = None;
        for part in &turn.content {
            match part {
                Input::File { file_id } | Input::Video { file_id } => file = Some(id(file_id)?),
                Input::Text { text } => prompt = Some(text.as_str()),
            }
        }
        let prompt = prompt
            .filter(|s| !s.trim().is_empty() && s.len() <= 8192)
            .ok_or(Error::InvalidInput)?;
        Ok((file.ok_or(Error::InvalidInput)?, prompt))
    }
}

pub async fn upload(mut form: axum::extract::Multipart) -> Result<Vec<u8>, Error> {
    use std::time::Duration;
    use tokio::time::timeout;
    let mut purpose = None;
    let mut file = None;
    timeout(Duration::from_secs(60), async {
        while let Some(field) = form.next_field().await.map_err(|_| Error::InvalidInput)? {
            match field.name() {
                Some("purpose") if purpose.is_none() => {
                    purpose = Some(field.text().await.map_err(|_| Error::InvalidInput)?)
                }
                Some("file") if file.is_none() && field.content_type() == Some("video/mp4") => {
                    file = Some(field.bytes().await.map_err(|_| Error::InvalidInput)?)
                }
                _ => return Err(Error::InvalidInput),
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| Error::Timeout)??;
    if purpose.as_deref() != Some("user_data") {
        return Err(Error::InvalidInput);
    }
    Ok(file.ok_or(Error::InvalidInput)?.to_vec())
}
