use super::*;
use crate::http::inference::InvocationCredential as _;
use reqwest::multipart::{Form, Part};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct Speech {
    pub(in crate::http) model: String,
    #[serde(alias = "input")]
    pub(in crate::http) text: String,
    pub(in crate::http) voice_id: String,
    pub(in crate::http) language: Option<String>,
}
pub(super) async fn tts(
    State((gate, engine, voices, MediaStream { launch, downloads })): State<(
        super::super::inference::InvocationAccess,
        crate::invoke::Driver,
        storage::PgVoices,
        MediaStream,
    )>,
    headers: HeaderMap,
    auth: Credential,
    Json(body): Json<Speech>,
) -> Result<Response> {
    let i = auth.authenticate(&gate, "tts", 60).await?;
    let chars = body.text.chars().count();
    if body.text.trim().is_empty()
        || chars > CallOperation::Synthesize.limit(0) as usize
        || body.language.as_ref().is_some_and(|s| {
            s.len() > 16 || !s.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
        })
    {
        return Err(ErrorCode::InvalidInput);
    }
    if uses_grok(&launch.catalog, &i).await? {
        return super::grok::speech(engine, auth, headers, i, body).await;
    }
    let voice = match body.voice_id.as_str() {
        "ara" | "rex" | "sal" | "eve" | "leo" => None,
        key => Some(voice::ready(&voices, &i, id(key)?).await?),
    };
    let cmd = invocation_command(&i, &headers, "tts", None, &(i.grant.get(), &body))?;
    let intent = begin(
        &launch,
        &i,
        cmd,
        Request {
            operation: "tts",
            model: &body.model,
            meter: spec(CallOperation::Synthesize),
            bound: Some(chars as u32),
            voice: voice.as_ref(),
            prompt: Some(&body.text),
        },
    )
    .await?;
    if let Some((job, c)) = intent.dispatch {
        let remote = voice
            .as_ref()
            .and_then(|v| v.remote_id.as_deref())
            .unwrap_or(&body.voice_id);
        let mut input = json!({"text":body.text,"voice_id":remote,"model":job.upstream});
        if let Some(lang) = body.language {
            input["language"] = lang.into()
        }
        let result = async {
            let res = media::send(c.request(Method::POST, "/v1/tts")?.json(&input)).await?;
            read_audio(res).await
        }
        .await;
        match result {
            Ok((mime, bytes)) => {
                publish(
                    &launch.media_jobs,
                    &launch.outbound.integrations,
                    &job,
                    chars as u32,
                    mime,
                    bytes,
                )
                .await?
            }
            Err(e) => failed(&launch.media_jobs, job.id, e).await?,
        }
    }
    download(
        &launch.media_jobs,
        &launch.outbound.integrations,
        &downloads,
        &i,
        intent.id,
        "tts",
    )
    .await
}

pub(super) async fn read_audio(res: reqwest::Response) -> media::Result<(&'static str, Vec<u8>)> {
    let audio = media::read(res, media::AUDIO_LIMIT).await?;
    let mime = if wav_ms(&audio).is_some() {
        "audio/wav"
    } else if audio.len() > 16
        && (audio.starts_with(b"ID3") || audio[0] == 255 && audio[1] & 224 == 224)
    {
        "audio/mpeg"
    } else {
        return Err(Failure::Unknown);
    };
    Ok((mime, audio))
}

// Only canonical PCM WAV. Derive the billable duration from complete frames,
// never from the declared rate, multipart fields, or elapsed HTTP latency.
fn wav_ms(data: &[u8]) -> Option<u32> {
    let word = |pos| Some(u16::from_le_bytes(data.get(pos..pos + 2)?.try_into().ok()?));
    let dword = |pos| Some(u32::from_le_bytes(data.get(pos..pos + 4)?.try_into().ok()?));
    if data.get(..4)? != b"RIFF"
        || data.get(8..16)? != b"WAVEfmt "
        || data.get(36..40)? != b"data"
        || dword(4)? as usize != data.len() - 8
        || dword(16)? != 16
        || word(20)? != 1
        || word(34)? != 16
    {
        return None;
    }
    let rate = dword(24)?;
    let channels = u32::from(word(22)?);
    let len = dword(40)?;
    if !(8000..=96000).contains(&rate)
        || !(1..=2).contains(&channels)
        || len == 0
        || len as usize != data.len() - 44
        || !len.is_multiple_of(2 * channels)
        || u32::from(word(32)?) != 2 * channels
        || dword(28)? != rate * 2 * channels
    {
        return None;
    }
    spec(CallOperation::Transcribe).duration(u64::from(len), u64::from(rate * 2 * channels))
}

pub(super) struct Sample {
    pub model: String,
    pub name: Option<String>,
    pub bytes: Vec<u8>,
    ms: u32,
}
impl Sample {
    pub async fn parse(mut form: Multipart) -> Result<Self> {
        let (mut model, mut name, mut bytes) = (None, None, None);
        while let Some(field) = form
            .next_field()
            .await
            .map_err(|_| ErrorCode::InvalidInput)?
        {
            match field.name() {
                Some("file" | "audio") if bytes.is_none() => {
                    bytes = Some(
                        field
                            .bytes()
                            .await
                            .map_err(|_| ErrorCode::InvalidInput)?
                            .to_vec(),
                    )
                }
                Some("model") if model.is_none() => {
                    model = Some(text(
                        field.text().await.map_err(|_| ErrorCode::InvalidInput)?,
                    )?)
                }
                Some("name") if name.is_none() => {
                    name = Some(text(
                        field.text().await.map_err(|_| ErrorCode::InvalidInput)?,
                    )?)
                }
                _ => return Err(ErrorCode::InvalidInput),
            }
        }
        let bytes = bytes
            .filter(|b| b.len() <= media::AUDIO_LIMIT)
            .ok_or(ErrorCode::InvalidInput)?;
        let ms = wav_ms(&bytes).ok_or(ErrorCode::InvalidInput)?;
        Ok(Self {
            model: model.ok_or(ErrorCode::InvalidInput)?,
            name,
            bytes,
            ms,
        })
    }
    pub fn form(self, key: &'static str) -> Result<Form> {
        let audio = Part::bytes(self.bytes)
            .file_name("audio.wav")
            .mime_str("audio/wav")
            .map_err(|_| ErrorCode::InvalidInput)?;
        let mut form = Form::new().part(key, audio);
        if let Some(name) = self.name {
            form = form.text("name", name)
        }
        Ok(form)
    }
}
pub(super) async fn stt(
    State((gate, engine, MediaStream { launch, downloads })): State<(
        super::super::inference::InvocationAccess,
        crate::invoke::Driver,
        MediaStream,
    )>,
    headers: HeaderMap,
    auth: Credential,
    form: Multipart,
) -> Result<Response> {
    let i = auth.authenticate(&gate, "stt", 30).await?;
    if uses_grok(&launch.catalog, &i).await? {
        return super::grok::transcription(engine, auth, i, headers, form).await;
    }
    let _slot = downloads.0.try_acquire().map_err(|_| ErrorCode::Capacity)?;
    let audio = Sample::parse(form).await?;
    if audio.name.is_some() {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = invocation_command(
        &i,
        &headers,
        "stt",
        None,
        &(i.grant.get(), &audio.model, digest(&audio.bytes)),
    )?;
    let ms = audio.ms;
    let intent = begin(
        &launch,
        &i,
        cmd,
        Request {
            operation: "stt",
            model: &audio.model,
            meter: spec(CallOperation::Transcribe),
            bound: Some(ms),
            voice: None,
            prompt: None,
        },
    )
    .await?;
    if let Some((job, c)) = intent.dispatch {
        let form = audio.form("file")?.text("model", job.upstream.clone());
        let result = async {
            let reply = media::json(c.request(Method::POST, "/v1/stt")?.multipart(form)).await?;
            let transcript = reply["text"].as_str().ok_or(Failure::Unknown)?;
            serde_json::to_vec(&json!({"text":transcript,"duration_ms":ms}))
                .map_err(|_| Failure::Unknown)
        }
        .await;
        match result {
            Ok(data) => {
                publish(
                    &launch.media_jobs,
                    &launch.outbound.integrations,
                    &job,
                    ms,
                    "application/json",
                    data,
                )
                .await?
            }
            Err(e) => failed(&launch.media_jobs, job.id, e).await?,
        }
    }
    drop(_slot);
    download(
        &launch.media_jobs,
        &launch.outbound.integrations,
        &downloads,
        &i,
        intent.id,
        "stt",
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duration_is_measured_and_rounded_up() {
        let mut bytes = Vec::from(*b"RIFF\0\0\0\0WAVEfmt ");
        for n in [16u32, 65537, 8000, 16000, 1048578] {
            bytes.extend(n.to_le_bytes())
        }
        bytes.extend(b"data");
        bytes.extend(18u32.to_le_bytes());
        bytes.resize(62, 0);
        bytes[4..8].copy_from_slice(&54u32.to_le_bytes());
        assert_eq!(wav_ms(&bytes), Some(2));
        bytes[28] = 0;
        assert_eq!(wav_ms(&bytes), None);
    }
}
