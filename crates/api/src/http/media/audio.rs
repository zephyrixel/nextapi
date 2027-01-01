use crate::http::{error::Error, write::text};
use axum::extract::Multipart;
use serde::{Deserialize, Serialize};
use serde_json::json;
use wire::native::{
    Input,
    action::{Action, Kind},
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Speech {
    pub model: String,
    #[serde(alias = "input")]
    pub text: String,
    pub voice_id: String,
    pub language: Option<String>,
}
pub struct Sample {
    pub model: String,
    pub name: Option<String>,
    pub bytes: Vec<u8>,
}

impl Sample {
    pub async fn parse(mut form: Multipart) -> Result<Self, Error> {
        let (mut model, mut name, mut bytes) = (None, None, None);
        while let Some(field) = form.next_field().await.map_err(|_| Error::InvalidInput)? {
            match field.name() {
                Some("file" | "audio") if bytes.is_none() => {
                    bytes = Some(
                        field
                            .bytes()
                            .await
                            .map_err(|_| Error::InvalidInput)?
                            .to_vec(),
                    )
                }
                Some("model") if model.is_none() => {
                    model = Some(text(field.text().await.map_err(|_| Error::InvalidInput)?)?)
                }
                Some("name") if name.is_none() => {
                    name = Some(text(field.text().await.map_err(|_| Error::InvalidInput)?)?)
                }
                _ => return Err(Error::InvalidInput),
            }
        }
        Ok(Self {
            model: model.ok_or(Error::InvalidInput)?,
            name,
            bytes: bytes.ok_or(Error::InvalidInput)?,
        })
    }
}

pub async fn transcription(mut form: Multipart) -> Result<Input, Error> {
    let (mut model, mut file, mut language) = (None, None, None);
    while let Some(part) = form.next_field().await.map_err(|_| Error::InvalidInput)? {
        match part.name() {
            Some("model") if model.is_none() => {
                model = Some(part.text().await.map_err(|_| Error::InvalidInput)?)
            }
            Some("language") if language.is_none() => {
                language = Some(part.text().await.map_err(|_| Error::InvalidInput)?)
            }
            Some("file") if file.is_none() => {
                let bytes = part.bytes().await.map_err(|_| Error::InvalidInput)?;
                if bytes.is_empty() {
                    return Err(Error::InvalidInput);
                }
                file = Some(bytes.to_vec());
            }
            _ => return Err(Error::InvalidInput),
        }
    }
    let mut a = Action::new(
        Kind::Stt,
        model.ok_or(Error::InvalidInput)?,
        json!({"language":language}),
    );
    a.file = Some(file.ok_or(Error::InvalidInput)?);
    Ok(a.input())
}
