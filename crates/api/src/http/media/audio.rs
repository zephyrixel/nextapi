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

use super::Slots;
use crate::http::{
    inference::{Calls, Credential, respond},
    session::digest,
    write::metadata,
};
use application::audio::Audio;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::HeaderMap,
    response::Response,
    routing::post,
};
use gateway::{invoke::entry::Scope, media::voices};

async fn tts<A: Audio>(
    State((calls, audio)): State<(Calls, A)>,
    headers: HeaderMap,
    auth: Credential,
    Json(body): Json<Speech>,
) -> Result<Response, Error> {
    let i = auth.authenticate(&calls.gate, Scope::Synthesize).await?;
    let units =
        voices::speech_units(&body.text, body.language.as_deref()).ok_or(Error::InvalidInput)?;
    if i.uses_grok_media() {
        if !voices::valid_external_voice(&body.voice_id) {
            return Err(Error::InvalidInput);
        }
        let mut input =
            json!({"text":body.text,"voice_id":body.voice_id,"output_format":{"codec":"mp3"}});
        if let Some(lang) = body.language {
            input["language"] = lang.into();
        }
        return respond(
            calls,
            headers,
            auth,
            i,
            Action::new(Kind::Tts, body.model, input).input(),
            None,
        )
        .await;
    }
    let meta = metadata(&headers, None, &(i.grant.get(), &body))?;
    let speech = application::audio::Speech {
        units,
        voice_id: body.voice_id,
        model: body.model,
        text: body.text,
        language: body.language,
    };
    let (mime, data) = audio.synthesize(&i, meta, speech).await?;
    Ok(super::download(mime, data))
}
async fn stt<A: Audio>(
    State((calls, audio, slots)): State<(Calls, A, Slots)>,
    headers: HeaderMap,
    auth: Credential,
    form: Multipart,
) -> Result<Response, Error> {
    let i = auth.authenticate(&calls.gate, Scope::Transcribe).await?;
    if i.uses_grok_media() {
        return respond(calls, headers, auth, i, transcription(form).await?, None).await;
    }
    let slot = slots.try_acquire().map_err(|_| Error::Capacity)?;
    let sample = Sample::parse(form).await?;
    if sample.name.is_some() {
        return Err(Error::InvalidInput);
    }
    let meta = metadata(
        &headers,
        None,
        &(i.grant.get(), &sample.model, digest(&sample.bytes)),
    )?;
    let id = audio
        .transcribe(&i, meta, &sample.model, sample.bytes)
        .await?;
    drop(slot);
    let (mime, data) = audio.transcript(&i, id).await?;
    Ok(super::download(mime, data))
}
pub fn routes<A: Audio>(calls: Calls, audio: A, slots: Slots) -> Router {
    let speech = post(tts::<A>).with_state((calls.clone(), audio.clone()));
    let transcription = post(stt::<A>)
        .with_state((calls, audio, slots))
        .layer(DefaultBodyLimit::max(inference::media::AUDIO_LIMIT + 16384));
    Router::new()
        .route("/tts", speech.clone())
        .route("/v1/tts", speech)
        .route("/stt", transcription.clone())
        .route("/v1/stt", transcription)
}
