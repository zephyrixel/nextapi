use super::*;
use crate::http::inference::InvocationCredential as _;
use storage::pg::voices::Voice;

use runtime::media::voices::{self as service, load};
pub(super) use runtime::media::voices::{VoiceService, ready};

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
    let (mime, data) = service::preview(&voices, &i, key).await?;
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
    if !gateway::media::voices::valid_name(name) {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(())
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
    let audio = api::http::media::audio::Sample::parse(form).await?;
    audio::wav_ms(&audio.bytes).ok_or(ErrorCode::InvalidInput)?;
    let name = audio.name.as_deref().ok_or(ErrorCode::InvalidInput)?;
    validate(name)?;
    let cmd = write_metadata(
        &headers,
        None,
        &(i.grant.get(), name, &audio.model, digest(&audio.bytes)),
    )?;
    Ok(Json(
        service::create(&voices, &i, cmd, &audio.model, name, audio.bytes).await?,
    ))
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
    let cmd = write_metadata(
        &headers,
        Some(key),
        &(i.grant.get(), Some(body.name.as_str())),
    )?;
    service::change(&voices, cmd, &i, key, Some(&body.name)).await?;
    Ok(Json(load(&voices.voices, &i, key).await?))
}
pub(super) async fn delete(
    State((gate, voices)): State<(super::super::inference::InvocationAccess, VoiceService)>,
    headers: HeaderMap,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let i = auth.authenticate(&gate, "voices", 30).await?;
    let cmd = write_metadata(&headers, Some(key), &(i.grant.get(), None::<&str>))?;
    service::change(&voices, cmd, &i, key, None).await?;
    Ok(StatusCode::NO_CONTENT)
}
