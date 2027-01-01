use super::*;
use crate::http::inference::InvocationCredential as _;
use storage::pg::voices::Voice;

#[derive(Clone)]
pub(in crate::http) struct VoiceService {
    pub(in crate::http) outbound: MediaClient,
    pub(in crate::http) voices: storage::PgVoices,
}
async fn load(voices: &storage::PgVoices, i: &Invocation, key: i64) -> Result<Voice> {
    voices
        .voices(i, Some(key))
        .await?
        .pop()
        .ok_or(ErrorCode::NotFound)
}
pub(super) async fn ready(voices: &storage::PgVoices, i: &Invocation, key: i64) -> Result<Voice> {
    let v = load(voices, i, key).await?;
    if v.state != "ready" || v.remote_id.is_none() {
        return Err(ErrorCode::Conflict);
    }
    Ok(v)
}

pub(super) async fn list(
    State((gate, voices)): State<(super::super::inference::InvocationAccess, storage::PgVoices)>,
    auth: Credential,
) -> Result<Json<Vec<Voice>>> {
    let i = auth.authenticate(&gate, "voices", 60).await?;
    Ok(Json(voices.voices(&i, None).await?))
}
pub(super) async fn detail(
    State((gate, voices)): State<(super::super::inference::InvocationAccess, storage::PgVoices)>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<Json<Voice>> {
    let i = auth.authenticate(&gate, "voices", 60).await?;
    Ok(Json(load(&voices, &i, key).await?))
}
async fn connect(voices: &VoiceService, i: &Invocation, key: i64, model: &str) -> Result<Client> {
    let mut access = voices.voices.voice_access(i, key).await?;
    client(&voices.outbound, &mut access, model, "voices", None).await
}
pub(super) async fn preview(
    State((gate, voices, downloads)): State<(
        super::super::inference::InvocationAccess,
        VoiceService,
        crate::composition::Downloads,
    )>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<Response> {
    let i = auth.authenticate(&gate, "voices", 30).await?;
    let _permit = downloads.0.try_acquire().map_err(|_| ErrorCode::Capacity)?;
    let v = ready(&voices.voices, &i, key).await?;
    let c = connect(&voices, &i, key, &v.model).await?;
    let remote = v.remote_id.ok_or(ErrorCode::Conflict)?;
    let req = c
        .request(Method::GET, &format!("/v1/custom-voices/{remote}/audio"))
        .map_err(|_| ErrorCode::Upstream)?;
    let res = media::send(req).await.map_err(|_| ErrorCode::Upstream)?;
    let (mime, data) = audio::read_audio(res)
        .await
        .map_err(|_| ErrorCode::Upstream)?;
    Ok((
        [
            ("content-type", mime),
            ("cache-control", "private, no-store"),
        ],
        data,
    )
        .into_response())
}

fn validate(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(())
}

async fn finish(
    voices: &storage::PgVoices,
    key: i64,
    revision: i64,
    name: Option<&str>,
    result: media::Result<Option<String>>,
) -> Result<()> {
    let outcome = match &result {
        Ok(_) => "ok",
        Err(Failure::Unknown) => "review",
        Err(_) => "failed",
    };
    voices
        .voice_result(
            key,
            revision,
            result.as_ref().ok().and_then(Option::as_deref),
            name,
            outcome,
        )
        .await?;
    result.map(|_| ()).map_err(|_| ErrorCode::Upstream)
}

pub(super) async fn create(
    State((gate, voices, downloads)): State<(
        super::super::inference::InvocationAccess,
        VoiceService,
        crate::composition::Downloads,
    )>,
    headers: HeaderMap,
    auth: Credential,
    form: Multipart,
) -> Result<Json<Voice>> {
    let i = auth.authenticate(&gate, "voices", 12).await?;
    let _permit = downloads.0.try_acquire().map_err(|_| ErrorCode::Capacity)?;
    let audio = audio::Sample::parse(form).await?;
    let name = audio.name.as_deref().ok_or(ErrorCode::InvalidInput)?;
    validate(name)?;
    let (provider, _) = voices
        .outbound
        .integrations
        .as_ref()
        .and_then(|c| {
            c.upstream
                .oauth
                .iter()
                .find(|(_, p)| p.route(&audio.model, "voices").is_some())
        })
        .ok_or(ErrorCode::Unsatisfied)?;
    let cmd = invocation_command(
        &i,
        &headers,
        "create_voice",
        None,
        &(i.grant.get(), name, &audio.model, digest(&audio.bytes)),
    )?;
    let (key, fresh) = voices
        .voices
        .create_voice(cmd, &i, &audio.model, name, provider)
        .await?;
    if fresh {
        let result = async {
            let c = connect(&voices, &i, key, &audio.model)
                .await
                .map_err(|_| Failure::NotSent)?;
            let form = audio.form("audio").map_err(|_| Failure::NotSent)?;
            let reply = media::json(
                c.request(Method::POST, "/v1/custom-voices")?
                    .multipart(form),
            )
            .await?;
            let remote = media::handle(reply.get("voice_id").unwrap_or(&reply["id"]))?;
            Ok(Some(remote.to_owned()))
        }
        .await;
        finish(&voices.voices, key, 1, None, result).await?;
    }
    Ok(Json(load(&voices.voices, &i, key).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rename {
    name: String,
}
pub(super) async fn edit(
    State((gate, voices)): State<(super::super::inference::InvocationAccess, VoiceService)>,
    headers: HeaderMap,
    auth: Credential,
    Path(key): Path<i64>,
    Json(body): Json<Rename>,
) -> Result<Json<Voice>> {
    validate(&body.name)?;
    let i = auth.authenticate(&gate, "voices", 30).await?;
    change(&voices, &headers, &i, key, Some(&body.name)).await?;
    Ok(Json(load(&voices.voices, &i, key).await?))
}
pub(super) async fn delete(
    State((gate, voices)): State<(super::super::inference::InvocationAccess, VoiceService)>,
    headers: HeaderMap,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let i = auth.authenticate(&gate, "voices", 30).await?;
    change(&voices, &headers, &i, key, None).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn change(
    voices: &VoiceService,
    headers: &HeaderMap,
    i: &Invocation,
    key: i64,
    name: Option<&str>,
) -> Result<()> {
    let op = if name.is_some() {
        "rename_voice"
    } else {
        "delete_voice"
    };
    let cmd = invocation_command(i, headers, op, Some(key), &(i.grant.get(), name))?;
    let v = ready(&voices.voices, i, key).await?;
    let revision = id(&v.revision)?;
    if !voices
        .voices
        .change_voice(cmd, i, revision, name.is_none())
        .await?
    {
        return Ok(());
    }
    let result = async {
        let c = connect(voices, i, key, &v.model)
            .await
            .map_err(|_| Failure::NotSent)?;
        let path = format!("/v1/custom-voices/{}", v.remote_id.ok_or(Failure::NotSent)?);
        let req = match name {
            Some(value) => c
                .request(Method::PATCH, &path)?
                .json(&json!({"name":value})),
            None => c.request(Method::DELETE, &path)?,
        };
        media::send(req).await?;
        Ok(None)
    }
    .await;
    finish(&voices.voices, key, revision + 1, name, result).await
}
