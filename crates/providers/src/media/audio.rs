use super::{AUDIO_LIMIT, Client, Failure, Result, json, read, send};
use inference::MediaMeasurement;
use reqwest::{
    Method, Response,
    multipart::{Form, Part},
};
use serde_json::json;

pub async fn speech(
    client: &Client,
    model: &str,
    text: &str,
    voice: &str,
    language: Option<&str>,
) -> Result<(&'static str, Vec<u8>)> {
    let mut input = json!({"text":text,"voice_id":voice,"model":model});
    if let Some(language) = language {
        input["language"] = language.into();
    }
    read_audio(send(client.request(Method::POST, "/v1/tts")?.json(&input)).await?).await
}

pub async fn transcribe(client: &Client, model: &str, bytes: Vec<u8>) -> Result<String> {
    let form = sample("file", bytes, None)?.text("model", model.to_owned());
    let reply = json(client.request(Method::POST, "/v1/stt")?.multipart(form)).await?;
    reply["text"]
        .as_str()
        .map(str::to_owned)
        .ok_or(Failure::Unknown)
}

pub async fn read_audio(res: Response) -> Result<(&'static str, Vec<u8>)> {
    let audio = read(res, AUDIO_LIMIT).await?;
    let mime = if wav_measurement(&audio).is_some() {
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

pub fn sample(key: &'static str, bytes: Vec<u8>, name: Option<String>) -> Result<Form> {
    let audio = Part::bytes(bytes)
        .file_name("audio.wav")
        .mime_str("audio/wav")
        .map_err(|_| Failure::NotSent)?;
    let form = Form::new().part(key, audio);
    Ok(match name {
        Some(name) => form.text("name", name),
        None => form,
    })
}

// Only canonical PCM WAV. Derive the billable duration from complete frames,
// never from the declared rate, multipart fields, or elapsed HTTP latency.
pub fn wav_measurement(data: &[u8]) -> Option<MediaMeasurement> {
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
    Some(MediaMeasurement::Elapsed {
        ticks: u64::from(len),
        ticks_per_second: u64::from(rate * 2 * channels),
    })
}
