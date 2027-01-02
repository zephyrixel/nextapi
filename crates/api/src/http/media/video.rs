use crate::http::{error::Error, write::id};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub model: String,
    input: Vec<Turn>,
    pub max_output_tokens: Option<u32>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Turn {
    role: String,
    content: Vec<Input>,
}
#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    #[serde(rename = "input_text")]
    Text { text: String },
    #[serde(rename = "input_video")]
    Video { file_id: String },
    #[serde(rename = "input_file")]
    File { file_id: String },
}

impl Read {
    pub fn file_and_prompt(&self) -> Result<(i64, &str), Error> {
        let [turn] = self.input.as_slice() else {
            return Err(Error::InvalidInput);
        };
        if turn.role != "user" || turn.content.len() != 2 {
            return Err(Error::InvalidInput);
        }
        let mut file = None;
        let mut prompt = None;
        for part in &turn.content {
            match part {
                Input::File { file_id } | Input::Video { file_id } => file = Some(id(file_id)?),
                Input::Text { text } => prompt = Some(text.as_str()),
            }
        }
        let prompt = prompt
            .filter(|s| gateway::media::video::valid_prompt(s))
            .ok_or(Error::InvalidInput)?;
        Ok((file.ok_or(Error::InvalidInput)?, prompt))
    }
}

pub async fn upload(mut form: axum::extract::Multipart) -> Result<Vec<u8>, Error> {
    use std::time::Duration;
    use tokio::time::timeout;
    let mut purpose = None;
    let mut file = None;
    timeout(Duration::from_secs(60), async {
        while let Some(field) = form.next_field().await.map_err(|_| Error::InvalidInput)? {
            match field.name() {
                Some("purpose") if purpose.is_none() => {
                    purpose = Some(field.text().await.map_err(|_| Error::InvalidInput)?)
                }
                Some("file") if file.is_none() && field.content_type() == Some("video/mp4") => {
                    file = Some(field.bytes().await.map_err(|_| Error::InvalidInput)?)
                }
                _ => return Err(Error::InvalidInput),
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| Error::Timeout)??;
    if purpose.as_deref() != Some("user_data") {
        return Err(Error::InvalidInput);
    }
    Ok(file.ok_or(Error::InvalidInput)?.to_vec())
}

use super::Slots;
use crate::http::{
    inference::{Access, Credential},
    session::digest,
    write::metadata as write_metadata,
};
use application::video::{self, Files, Generate, Generated};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, OriginalUri, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use gateway::{
    invoke::entry::Scope,
    media::{
        admission::MediaOperation,
        video::{Options, Plan, resolution},
    },
};
use inference::media::VideoProtocol;
use serde_json::{Value, json};
type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Video {
    model: String,
    prompt: Option<String>,
    duration: Option<u32>,
    resolution: Option<String>,
    aspect_ratio: Option<String>,
    file_id: Option<String>,
    content: Option<Vec<Part>>,
    ratio: Option<String>,
    generate_audio: Option<bool>,
    watermark: Option<bool>,
}
#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Part {
    Text { text: String },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GrokVideo {
    model: String,
    prompt: String,
    duration: u32,
}

fn metadata(key: i64, a: gateway::media::video::Status) -> Value {
    let protocol = a.protocol();
    let ark = protocol == VideoProtocol::Seedance;
    let state = match a.state.as_str() {
        "settled" if ark => "succeeded",
        "settled" => "done",
        "released" => "failed",
        "review" => "review",
        _ => "running",
    };
    let mut data =
        json!({"id":key.to_string(),"request_id":key.to_string(),"model":a.model,"status":state});
    if let Some(units) = a.units {
        if protocol == VideoProtocol::Grok {
            data["video"] = json!({"duration_ms":units,"url":format!("/v1/videos/{key}/content")});
        } else if ark {
            data["usage"] = json!({"completion_tokens":units});
            data["content"] =
                json!({"video_url":format!("/api/v3{}/{key}/content", super::SEEDANCE)});
        } else {
            data["video"] = json!({"duration":units,"resolution":resolution(a.meter),"url":format!("/v1/videos/{key}/content")});
        }
    }
    data
}

fn operation(path: &str) -> &'static str {
    if path.contains(super::SEEDANCE) {
        "seedance"
    } else {
        "videos"
    }
}

async fn upload_request<F: Files>(
    State((gate, slots, files)): State<(Access, Slots, F)>,
    headers: HeaderMap,
    auth: Credential,
    form: Multipart,
) -> Result<Json<Value>> {
    let i = auth.authenticate(&gate, Scope::VideoUpload).await?;
    let _slot = slots.try_acquire().map_err(|_| Error::Capacity)?;
    let data = upload(form).await?;
    let len = data.len();
    let meta = write_metadata(&headers, None, &(i.grant.get(), digest(&data)))?;
    let task = files.upload(&i, meta, data).await?;
    Ok(Json(
        json!({"id":task.to_string(),"object":"file","purpose":"user_data","bytes":len}),
    ))
}

async fn delete_file<F: Files>(
    State((gate, files)): State<(Access, F)>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<Json<Value>> {
    let i = auth.authenticate(&gate, Scope::VideoUpload).await?;
    files.delete(&i, key).await?;
    Ok(Json(json!({"id":key.to_string(),"deleted":true})))
}

async fn file<F: Files>(
    State((gate, slots, files)): State<(Access, Slots, F)>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<Response> {
    let i = auth.authenticate(&gate, Scope::VideoContent).await?;
    let _slot = slots.try_acquire().map_err(|_| Error::Capacity)?;
    Ok((
        [
            ("content-type", "video/mp4"),
            ("cache-control", "private, no-store"),
        ],
        files.file(&i, key).await?,
    )
        .into_response())
}

async fn create<G: Generate>(
    State((gate, videos)): State<(Access, G)>,
    mut headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    auth: Credential,
    Json(body): Json<Value>,
) -> Result<Response> {
    let i = auth.authenticate(&gate, Scope::VideoSubmit).await?;
    let (model, meta, plan) = if uri.path().ends_with("/videos/generations") && i.uses_grok_media()
    {
        let body: GrokVideo = serde_json::from_value(body).map_err(|_| Error::InvalidInput)?;
        headers
            .entry("idempotency-key")
            .or_insert_with(|| i.id.get().into());
        let meta = write_metadata(&headers, None, &(i.grant.get(), &body))?;
        (body.model, meta, Plan::grok(body.prompt, body.duration))
    } else {
        let body: Video = serde_json::from_value(body).map_err(|_| Error::InvalidInput)?;
        let operation = match uri.path().rsplit('/').next() {
            Some("tasks") => MediaOperation::Seedance,
            Some("edits") => MediaOperation::VideoEdit,
            Some("extensions") => MediaOperation::VideoExtension,
            _ => MediaOperation::Video,
        };
        let meta = write_metadata(&headers, None, &(i.grant.get(), operation.name(), &body))?;
        let options = Options {
            prompt: body.prompt,
            content: body
                .content
                .map(|parts| parts.into_iter().map(|Part::Text { text }| text).collect()),
            duration: body.duration,
            resolution: body.resolution,
            aspect_ratio: body.aspect_ratio,
            ratio: body.ratio,
            generate_audio: body.generate_audio,
            watermark: body.watermark,
            file: body.file_id.as_deref().map(id).transpose()?,
        };
        (body.model, meta, options.plan(operation))
    };
    let wait = headers.get("prefer").is_none_or(|v| v != "respond-async");
    Ok(
        match videos
            .generate(&i, meta, model, plan.ok_or(Error::InvalidInput)?, wait)
            .await?
        {
            Generated::Accepted(id, record) => {
                (StatusCode::ACCEPTED, Json(metadata(id, record))).into_response()
            }
            Generated::Content(mime, data) => super::download(mime, data),
        },
    )
}

async fn status<G: Generate>(
    State((gate, videos)): State<(Access, G)>,
    auth: Credential,
    OriginalUri(uri): OriginalUri,
    Path(key): Path<i64>,
) -> Result<Json<Value>> {
    let i = auth.authenticate(&gate, Scope::VideoStatus).await?;
    Ok(Json(metadata(
        key,
        videos.status(&i, key, operation(uri.path())).await?,
    )))
}

async fn cancel<G: Generate>(
    State((gate, videos)): State<(Access, G)>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let i = auth.authenticate(&gate, Scope::Seedance).await?;
    StatusCode::from_u16(videos.cancel(&i, key).await?).map_err(|_| Error::Upstream)
}

async fn content<F: Files>(
    State((gate, slots, files)): State<(Access, Slots, F)>,
    auth: Credential,
    OriginalUri(uri): OriginalUri,
    Path(key): Path<i64>,
) -> Result<Response> {
    let i = auth.authenticate(&gate, Scope::VideoContent).await?;
    let _slot = slots.try_acquire().map_err(|_| Error::Capacity)?;
    let (mime, data) = files.get(&i, key, operation(uri.path())).await?;
    Ok(super::download(mime, data))
}

pub(in crate::http) async fn understand(
    video: &impl Generate,
    gate: &Access,
    headers: &HeaderMap,
    auth: Credential,
    input: Read,
) -> Result<Response> {
    let i = auth.authenticate(gate, Scope::VideoRead).await?;
    let (file, prompt) = input.file_and_prompt()?;
    let meta = write_metadata(headers, None, &(i.grant.get(), &input))
        .map_err(|_| application::write::Failure::Invalid);
    let read = video::Read {
        file,
        prompt: prompt.to_owned(),
        model: input.model,
        max_output_tokens: input.max_output_tokens,
    };
    let (mime, data) = video.understand(&i, meta, read).await?;
    Ok(super::download(mime, data))
}

pub fn routes<F: Files, G: Generate>(gate: Access, files: F, videos: G, slots: Slots) -> Router {
    let transfer = (gate.clone(), slots, files.clone());
    let upload = post(upload_request::<F>)
        .with_state(transfer.clone())
        .layer(DefaultBodyLimit::max(inference::media::VIDEO_LIMIT + 16384));
    let file = get(file::<F>)
        .with_state(transfer.clone())
        .merge(delete(delete_file::<F>).with_state((gate.clone(), files)));
    let submit = post(create::<G>).with_state((gate.clone(), videos.clone()));
    let status = get(status::<G>).with_state((gate.clone(), videos.clone()));
    let seedance_status = status
        .clone()
        .merge(delete(cancel::<G>).with_state((gate, videos)));
    let content = get(content::<F>).with_state(transfer);
    let mut router = Router::new();
    for prefix in ["", "/v1"] {
        router = router
            .route(&format!("{prefix}/files"), upload.clone())
            .route(&format!("{prefix}/files/{{id}}"), file.clone());
        for action in ["", "/generations", "/edits", "/extensions"] {
            let path = format!("{prefix}/videos{action}");
            router = router
                .route(&path, submit.clone())
                .route(&format!("{path}/{{id}}"), status.clone())
                .route(&format!("{path}/{{id}}/content"), content.clone());
        }
    }
    for prefix in ["", "/v1", "/v3", "/api/v3"] {
        let path = format!("{prefix}{}", super::SEEDANCE);
        router = router
            .route(&path, submit.clone())
            .route(&format!("{path}/{{id}}"), seedance_status.clone())
            .route(&format!("{path}/{{id}}/content"), content.clone());
    }
    router
}
