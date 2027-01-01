use super::*;
use crate::http::inference::InvocationCredential as _;

pub(super) use api::http::media::audio::Speech;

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
    let meta = write_metadata(&headers, None, &(i.grant.get(), &body))?;
    let intent = begin(
        &launch,
        &i,
        meta,
        Request {
            operation: MediaOperation::Speech,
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
        runtime::media::audio::synthesize(
            &launch,
            &job,
            &c,
            &body.text,
            remote,
            body.language.as_deref(),
            chars as u32,
        )
        .await?;
    }
    download(
        &launch.media_jobs,
        &launch.outbound.transport,
        &downloads,
        &i,
        intent.id,
        "tts",
    )
    .await
}

pub(super) use runtime::media::audio::duration as wav_ms;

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
    let audio = api::http::media::audio::Sample::parse(form).await?;
    if audio.name.is_some() {
        return Err(ErrorCode::InvalidInput);
    }
    let meta = write_metadata(
        &headers,
        None,
        &(i.grant.get(), &audio.model, digest(&audio.bytes)),
    )?;
    let ms = wav_ms(&audio.bytes).ok_or(ErrorCode::InvalidInput)?;
    let intent = begin(
        &launch,
        &i,
        meta,
        Request {
            operation: MediaOperation::Transcription,
            model: &audio.model,
            meter: spec(CallOperation::Transcribe),
            bound: Some(ms),
            voice: None,
            prompt: None,
        },
    )
    .await?;
    if let Some((job, c)) = intent.dispatch {
        runtime::media::audio::transcribe(&launch, &job, &c, audio.bytes, ms).await?;
    }
    drop(_slot);
    download(
        &launch.media_jobs,
        &launch.outbound.transport,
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
