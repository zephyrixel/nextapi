use super::{
    Error,
    admission::{MediaClient, client},
    failure,
};
use application::write::WriteMeta;
use gateway::chat::Invocation;
use providers::media::{self, Client, Failure};
use storage::pg::voices::Voice;

type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Clone)]
pub struct VoiceService {
    pub outbound: MediaClient,
    pub voices: storage::PgVoices,
}
pub async fn load(voices: &storage::PgVoices, i: &Invocation, key: i64) -> Result<Voice> {
    voices
        .voices(i, Some(key))
        .await?
        .pop()
        .ok_or(Error::NotFound)
}
pub async fn ready(voices: &storage::PgVoices, i: &Invocation, key: i64) -> Result<Voice> {
    let v = load(voices, i, key).await?;
    if v.state != "ready" || v.remote_id.is_none() {
        return Err(Error::Conflict);
    }
    Ok(v)
}

async fn connect(voices: &VoiceService, i: &Invocation, key: i64, model: &str) -> Result<Client> {
    let mut access = voices.voices.voice_access(i, key).await?;
    client(&voices.outbound, &mut access, model, "voices", None).await
}
async fn finish(
    voices: &storage::PgVoices,
    key: i64,
    revision: i64,
    name: Option<&str>,
    result: media::Result<Option<String>>,
) -> Result<()> {
    let outcome = gateway::media::voices::outcome(
        result.as_ref().map(|_| ()).map_err(|error| failure(*error)),
    );
    voices
        .voice_result(
            key,
            revision,
            result.as_ref().ok().and_then(Option::as_deref),
            name,
            outcome,
        )
        .await?;
    result.map(|_| ()).map_err(|_| Error::Upstream)
}

pub async fn create(
    voices: &VoiceService,
    i: &Invocation,
    cmd: WriteMeta,
    model: &str,
    name: &str,
    bytes: Vec<u8>,
) -> Result<Voice, Error> {
    let (provider, _) = voices
        .outbound
        .transport
        .as_ref()
        .and_then(|c| {
            c.connections
                .oauth
                .iter()
                .find(|(_, p)| p.route(model, "voices").is_some())
        })
        .ok_or(Error::Unsatisfied)?;
    let (key, fresh) = voices
        .voices
        .create_voice(cmd, i, model, name, provider)
        .await?;
    if fresh {
        let result = async {
            let c = connect(voices, i, key, model)
                .await
                .map_err(|_| Failure::NotSent)?;
            media::voices::create(&c, name, bytes).await.map(Some)
        }
        .await;
        finish(&voices.voices, key, 1, None, result).await?;
    }
    load(&voices.voices, i, key).await
}

pub async fn change(
    voices: &VoiceService,
    cmd: WriteMeta,
    i: &Invocation,
    key: i64,
    name: Option<&str>,
) -> Result<(), Error> {
    let v = ready(&voices.voices, i, key).await?;
    let revision = v
        .revision
        .parse::<i64>()
        .ok()
        .filter(|&value| value > 0)
        .ok_or(Error::InvalidInput)?;
    if !voices
        .voices
        .change_voice(cmd, key, i, revision, name.is_none())
        .await?
    {
        return Ok(());
    }
    let result = async {
        let c = connect(voices, i, key, &v.model)
            .await
            .map_err(|_| Failure::NotSent)?;
        let remote = v.remote_id.ok_or(Failure::NotSent)?;
        media::voices::change(&c, &remote, name).await?;
        Ok(None)
    }
    .await;
    finish(&voices.voices, key, revision + 1, name, result).await
}

pub async fn preview(
    voices: &VoiceService,
    i: &Invocation,
    key: i64,
) -> Result<(&'static str, Vec<u8>)> {
    let voice = ready(&voices.voices, i, key).await?;
    let client = connect(voices, i, key, &voice.model).await?;
    media::voices::preview(&client, &voice.remote_id.ok_or(Error::Conflict)?)
        .await
        .map_err(|_| Error::Upstream)
}
