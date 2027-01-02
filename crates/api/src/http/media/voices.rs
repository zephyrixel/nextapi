use super::{Slots, audio};
use crate::http::{
    error::Error,
    inference::{Access, Credential},
    session::digest,
    write::metadata as write_metadata,
};
use application::audio::Voices;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use gateway::invoke::entry::Scope;
use serde::{Deserialize, Serialize};
type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize)]
struct Voice {
    id: String,
    model: String,
    name: String,
    state: String,
    revision: String,
}
impl From<gateway::media::voices::Voice> for Voice {
    fn from(v: gateway::media::voices::Voice) -> Self {
        Self {
            id: v.id.to_string(),
            model: v.model,
            name: v.name,
            state: v.state,
            revision: v.revision.to_string(),
        }
    }
}
async fn list<V: Voices>(
    State((gate, voices)): State<(Access, V)>,
    auth: Credential,
) -> Result<Json<Vec<Voice>>> {
    let i = auth.authenticate(&gate, Scope::VoiceRead).await?;
    Ok(Json(
        voices.list(&i).await?.into_iter().map(Into::into).collect(),
    ))
}
async fn detail<V: Voices>(
    State((gate, voices)): State<(Access, V)>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<Json<Voice>> {
    let i = auth.authenticate(&gate, Scope::VoiceRead).await?;
    Ok(Json(voices.detail(&i, key).await?.into()))
}
async fn preview<V: Voices>(
    State((gate, voices, downloads)): State<(Access, V, Slots)>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<Response> {
    let i = auth.authenticate(&gate, Scope::VoiceUpdate).await?;
    let _permit = downloads.try_acquire().map_err(|_| Error::Capacity)?;
    let (mime, data) = voices.preview(&i, key).await?;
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
        return Err(Error::InvalidInput);
    }
    Ok(())
}

async fn create<V: Voices>(
    State((gate, voices, downloads)): State<(Access, V, Slots)>,
    headers: HeaderMap,
    auth: Credential,
    form: Multipart,
) -> Result<Json<Voice>> {
    let i = auth.authenticate(&gate, Scope::VoiceCreate).await?;
    let _permit = downloads.try_acquire().map_err(|_| Error::Capacity)?;
    let audio = audio::Sample::parse(form).await?;
    let name = audio.name.as_deref().ok_or(Error::InvalidInput)?;
    validate(name)?;
    let cmd = write_metadata(
        &headers,
        None,
        &(i.grant.get(), name, &audio.model, digest(&audio.bytes)),
    )?;
    Ok(Json(
        voices
            .create(&i, cmd, &audio.model, name, audio.bytes)
            .await?
            .into(),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rename {
    name: String,
}
async fn edit<V: Voices>(
    State((gate, voices)): State<(Access, V)>,
    headers: HeaderMap,
    auth: Credential,
    Path(key): Path<i64>,
    Json(body): Json<Rename>,
) -> Result<Json<Voice>> {
    validate(&body.name)?;
    let i = auth.authenticate(&gate, Scope::VoiceUpdate).await?;
    let cmd = write_metadata(
        &headers,
        Some(key),
        &(i.grant.get(), Some(body.name.as_str())),
    )?;
    Ok(Json(voices.rename(&i, cmd, key, &body.name).await?.into()))
}
async fn delete<V: Voices>(
    State((gate, voices)): State<(Access, V)>,
    headers: HeaderMap,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let i = auth.authenticate(&gate, Scope::VoiceUpdate).await?;
    let cmd = write_metadata(&headers, Some(key), &(i.grant.get(), None::<&str>))?;
    voices.delete(&i, cmd, key).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes<V: Voices>(gate: Access, voices: V, slots: Slots) -> Router {
    let state = (gate.clone(), voices.clone());
    let uploads = (gate, voices, slots);
    let collection = get(list::<V>)
        .with_state(state.clone())
        .merge(post(create::<V>).with_state(uploads.clone()))
        .layer(DefaultBodyLimit::max(inference::media::AUDIO_LIMIT + 16384));
    let voice = get(detail::<V>)
        .patch(edit::<V>)
        .delete(delete::<V>)
        .with_state(state);
    let preview = get(preview::<V>).with_state(uploads);
    let mut router = Router::new();
    for prefix in ["", "/v1"] {
        router = router
            .route(&format!("{prefix}/custom-voices"), collection.clone())
            .route(&format!("{prefix}/custom-voices/{{id}}"), voice.clone())
            .route(
                &format!("{prefix}/custom-voices/{{id}}/audio"),
                preview.clone(),
            );
    }
    router
}
