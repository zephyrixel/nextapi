use super::{Error, admission::MediaLaunch, artifacts, failure};
use gateway::media::jobs::Job;
use providers::media::{Client, audio};

pub(super) fn duration(data: &[u8]) -> Option<u32> {
    use gateway::meter::{self, CallOperation};
    meter::media_units(
        meter::spec(CallOperation::Transcribe),
        audio::wav_measurement(data)?,
    )
}

async fn synthesize(
    launch: &MediaLaunch,
    job: &Job,
    client: &Client,
    text: &str,
    voice: &str,
    language: Option<&str>,
    units: u32,
) -> Result<(), Error> {
    let sealing = &launch
        .outbound
        .transport
        .as_ref()
        .ok_or(Error::Unavailable)?
        .sealing;
    let outcome = audio::speech(client, &job.upstream, text, voice, language)
        .await
        .map(|(mime, data)| artifacts::output(sealing, job.claim.call.get(), units, mime, data))
        .map_err(failure);
    artifacts::complete(&launch.media_jobs, job, outcome).await
}

async fn transcribe(
    launch: &MediaLaunch,
    job: &Job,
    client: &Client,
    audio: Vec<u8>,
    milliseconds: u32,
) -> Result<(), Error> {
    use gateway::media::Failure;
    let sealing = &launch
        .outbound
        .transport
        .as_ref()
        .ok_or(Error::Unavailable)?
        .sealing;
    let outcome = async {
        let transcript = audio::transcribe(client, &job.upstream, audio)
            .await
            .map_err(failure)?;
        let data =
            serde_json::to_vec(&serde_json::json!({"text":transcript,"duration_ms":milliseconds}))
                .map_err(|_| Failure::Unknown)?;
        Ok(artifacts::output(
            sealing,
            job.claim.call.get(),
            milliseconds,
            "application/json",
            data,
        ))
    }
    .await;
    artifacts::complete(&launch.media_jobs, job, outcome).await
}

use super::admission::{Request, begin};
use application::{audio::Speech, write::WriteMeta};
use gateway::{
    chat::Invocation,
    media::{admission::MediaOperation, voices},
    meter::{CallOperation, spec},
};

#[derive(Clone)]
pub struct Audio {
    pub launch: MediaLaunch,
    pub voices: storage::PgVoices,
}
impl application::audio::Audio for Audio {
    async fn synthesize(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        speech: Speech,
    ) -> Result<(String, Vec<u8>), Error> {
        let voice = match voices::custom_voice(&speech.voice_id).ok_or(Error::Invalid)? {
            None => None,
            Some(key) => Some(super::voices::ready(&self.voices, i, key).await?),
        };
        let intent = begin(
            &self.launch,
            i,
            meta,
            Request {
                operation: MediaOperation::Speech,
                model: &speech.model,
                meter: spec(CallOperation::Synthesize),
                bound: Some(speech.units),
                voice: voice.as_ref(),
                prompt: Some(&speech.text),
            },
        )
        .await?;
        if let Some((job, c)) = intent.dispatch {
            let remote = voice
                .as_ref()
                .and_then(|v| v.remote_id.as_deref())
                .unwrap_or(&speech.voice_id);
            synthesize(
                &self.launch,
                &job,
                &c,
                &speech.text,
                remote,
                speech.language.as_deref(),
                speech.units,
            )
            .await?;
        }
        self.launch.download(i, intent.id, "tts").await
    }
    async fn transcribe(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        model: &str,
        bytes: Vec<u8>,
    ) -> Result<i64, Error> {
        let ms = duration(&bytes).ok_or(Error::Invalid)?;
        let intent = begin(
            &self.launch,
            i,
            meta,
            Request {
                operation: MediaOperation::Transcription,
                model,
                meter: spec(CallOperation::Transcribe),
                bound: Some(ms),
                voice: None,
                prompt: None,
            },
        )
        .await?;
        if let Some((job, c)) = intent.dispatch {
            transcribe(&self.launch, &job, &c, bytes, ms).await?;
        }
        Ok(intent.id)
    }
    async fn transcript(&self, i: &Invocation, id: i64) -> Result<(String, Vec<u8>), Error> {
        self.launch.download(i, id, "stt").await
    }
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
        assert_eq!(duration(&bytes), Some(2));
        bytes[28] = 0;
        assert_eq!(duration(&bytes), None);
    }
}
