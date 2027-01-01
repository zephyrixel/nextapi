use super::{Error, admission::MediaLaunch, artifacts, failure};
use providers::media::{Client, audio};
use storage::pg::production::Job;

pub fn duration(data: &[u8]) -> Option<u32> {
    use gateway::meter::{self, CallOperation};
    meter::media_units(
        meter::spec(CallOperation::Transcribe),
        audio::wav_measurement(data)?,
    )
}

pub async fn synthesize(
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
        .map(|(mime, data)| artifacts::output(sealing, job.id, units, mime, data))
        .map_err(failure);
    artifacts::complete(&launch.media_jobs, job, outcome).await
}

pub async fn transcribe(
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
            job.id,
            milliseconds,
            "application/json",
            data,
        ))
    }
    .await;
    artifacts::complete(&launch.media_jobs, job, outcome).await
}
