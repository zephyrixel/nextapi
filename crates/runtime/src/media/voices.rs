use super::{
    Error,
    admission::{MediaClient, client},
    failure,
};
use application::write::WriteMeta;
use gateway::chat::Invocation;
use gateway::media::voices::Voice;
use providers::media::{self, Client, Failure};

type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Clone)]
pub struct VoiceService {
    pub outbound: MediaClient,
    pub voices: storage::PgVoices,
    pub tasks: tokio_util::task::TaskTracker,
}
async fn load(voices: &storage::PgVoices, i: &Invocation, key: i64) -> Result<Voice> {
    voices
        .voices(i, Some(key))
        .await?
        .pop()
        .ok_or(Error::Missing)
}
pub(super) async fn ready(voices: &storage::PgVoices, i: &Invocation, key: i64) -> Result<Voice> {
    let v = load(voices, i, key).await?;
    if !v.ready() {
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

async fn create(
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
        .ok_or(Error::Denied)?;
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

async fn change(
    voices: &VoiceService,
    cmd: WriteMeta,
    i: &Invocation,
    key: i64,
    name: Option<&str>,
) -> Result<(), Error> {
    let v = ready(&voices.voices, i, key).await?;
    let revision = v.revision;
    if !voices
        .voices
        .change_voice(cmd, key, i, revision, name.is_none())
        .await?
    {
        return Ok(());
    }
    let service = voices.clone();
    let invocation = i.clone();
    let name = name.map(str::to_owned);
    crate::run_tracked(&voices.tasks, async move {
        let result = async {
            let c = connect(&service, &invocation, key, &v.model)
                .await
                .map_err(|_| Failure::NotSent)?;
            let remote = v.remote_id.ok_or(Failure::NotSent)?;
            media::voices::change(&c, &remote, name.as_deref()).await?;
            Ok(None)
        }
        .await;
        finish(&service.voices, key, revision + 1, name.as_deref(), result).await
    })
    .await
}

async fn preview(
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

impl application::audio::Voices for VoiceService {
    async fn list(&self, i: &Invocation) -> Result<Vec<Voice>> {
        Ok(self.voices.voices(i, None).await?)
    }
    async fn detail(&self, i: &Invocation, key: i64) -> Result<Voice> {
        load(&self.voices, i, key).await
    }
    async fn preview(&self, i: &Invocation, key: i64) -> Result<(&'static str, Vec<u8>)> {
        preview(self, i, key).await
    }
    async fn create(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        model: &str,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<Voice> {
        super::audio::duration(&bytes).ok_or(Error::Invalid)?;
        let (service, invocation, model, name) =
            (self.clone(), i.clone(), model.to_owned(), name.to_owned());
        crate::run_tracked(&self.tasks, async move {
            create(&service, &invocation, meta, &model, &name, bytes).await
        })
        .await
    }
    async fn rename(&self, i: &Invocation, meta: WriteMeta, key: i64, name: &str) -> Result<Voice> {
        change(self, meta, i, key, Some(name)).await?;
        load(&self.voices, i, key).await
    }
    async fn delete(&self, i: &Invocation, meta: WriteMeta, key: i64) -> Result<()> {
        change(self, meta, i, key, None).await
    }
}
