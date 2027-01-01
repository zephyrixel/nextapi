use super::*;
use crate::http::inference::InvocationCredential as _;
use ::inference::MediaMeasurement;
use base64::{Engine, engine::general_purpose::STANDARD};
use gateway::media::video::resolution;
use tokio::time::{Duration, sleep};

pub(super) async fn upload(
    State((gate, downloads, transport, jobs)): State<(
        super::super::inference::InvocationAccess,
        crate::composition::Downloads,
        Option<Transport>,
        storage::PgMediaJobs,
    )>,
    headers: HeaderMap,
    auth: Credential,
    form: Multipart,
) -> Result<Json<Value>> {
    let i = auth.authenticate(&gate, "video_upload", 12).await?;
    let _permit = downloads.0.try_acquire().map_err(|_| ErrorCode::Capacity)?;
    let data = api::http::media::video::upload(form).await?;
    if data.len() > media::VIDEO_LIMIT
        || !matches!(media::video_duration(&data), Some(MediaMeasurement::Elapsed {
            ticks, ticks_per_second,
        }) if ticks <= 120 * ticks_per_second)
    {
        return Err(ErrorCode::InvalidInput);
    }
    let len = data.len();
    let meta = write_metadata(&headers, None, &(i.grant.get(), digest(&data)))?;
    let task = runtime::media::artifacts::stage(&jobs, transport.as_ref(), meta, &i, data).await?;
    Ok(Json(
        json!({"id":task.to_string(),"object":"file","purpose":"user_data","bytes":len}),
    ))
}

pub(super) async fn delete_file(
    State((gate, jobs)): State<(
        super::super::inference::InvocationAccess,
        storage::PgMediaJobs,
    )>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<Json<Value>> {
    let i = auth.authenticate(&gate, "video_upload", 12).await?;
    jobs.delete_video(&i, key).await?;
    Ok(Json(json!({"id":key.to_string(),"deleted":true})))
}

pub(super) async fn file(
    State((gate, transport, jobs, downloads)): State<(
        super::super::inference::InvocationAccess,
        Option<Transport>,
        storage::PgMediaJobs,
        crate::composition::Downloads,
    )>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<Response> {
    let i = auth.authenticate(&gate, "video_read", 60).await?;
    let _permit = downloads.0.try_acquire().map_err(|_| ErrorCode::Capacity)?;
    Ok((
        [
            ("content-type", "video/mp4"),
            ("cache-control", "private, no-store"),
        ],
        runtime::media::artifacts::staged(&jobs, transport.as_ref(), &i, key).await?,
    )
        .into_response())
}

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

impl Video {
    fn validate(&self, op: &str) -> Result<(String, u16, u32)> {
        let duration = self.duration.unwrap_or(5);
        let height = match self.resolution.as_deref().unwrap_or("720p") {
            "480p" => 480,
            "720p" => 720,
            "1080p" if op == "seedance" => 1080,
            _ => return Err(ErrorCode::InvalidInput),
        };
        if !(1..=15).contains(&duration)
            || self
                .ratio
                .iter()
                .chain(&self.aspect_ratio)
                .any(|s| !matches!(s.as_str(), "16:9" | "9:16" | "1:1" | "4:3" | "3:4" | "21:9"))
        {
            return Err(ErrorCode::InvalidInput);
        }
        let prompt = if op == "seedance" {
            if self.prompt.is_some() || self.file_id.is_some() || self.aspect_ratio.is_some() {
                return Err(ErrorCode::InvalidInput);
            }
            let Some([Part::Text { text }]) = self.content.as_deref() else {
                return Err(ErrorCode::InvalidInput);
            };
            text
        } else {
            if self.file_id.is_some() != matches!(op, "edits" | "extensions")
                || self.content.is_some()
                || self.ratio.is_some()
                || self.generate_audio.is_some()
                || self.watermark.is_some()
            {
                return Err(ErrorCode::InvalidInput);
            }
            self.prompt.as_ref().ok_or(ErrorCode::InvalidInput)?
        };
        if prompt.trim().is_empty() || prompt.len() > 8192 {
            return Err(ErrorCode::InvalidInput);
        }
        Ok((prompt.to_owned(), height, duration))
    }
}

pub(super) async fn create(
    State((gate, streaming)): State<(super::super::inference::InvocationAccess, MediaStream)>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    auth: Credential,
    Json(body): Json<Value>,
) -> Result<Response> {
    let i = auth.authenticate(&gate, "videos", 30).await?;
    if uri.path().ends_with("/videos/generations")
        && uses_grok(&streaming.launch.catalog, &i).await?
    {
        let request = serde_json::from_value(body).map_err(|_| ErrorCode::InvalidInput)?;
        return grok_video(&streaming, &i, headers, request).await;
    }
    let body: Video = serde_json::from_value(body).map_err(|_| ErrorCode::InvalidInput)?;
    let operation = match uri.path().rsplit('/').next() {
        Some("tasks") => MediaOperation::Seedance,
        Some("edits") => MediaOperation::VideoEdit,
        Some("extensions") => MediaOperation::VideoExtension,
        _ => MediaOperation::Video,
    };
    let op = operation.name();
    let (prompt, height, mut duration) = body.validate(op)?;
    let meta = write_metadata(&headers, None, &(i.grant.get(), op, &body))?;
    let _permit = streaming
        .downloads
        .0
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let ark = op == "seedance";
    let meter = spec(if ark {
        CallOperation::VideoTokens
    } else {
        CallOperation::video(height).ok_or(ErrorCode::InvalidInput)?
    });
    let mut input = if ark {
        json!({"content":body.content,"ratio":body.ratio.as_deref().unwrap_or("16:9"),"generate_audio":body.generate_audio.unwrap_or(false),"watermark":body.watermark.unwrap_or(true)})
    } else {
        json!({"prompt":prompt})
    };
    if let Some(file) = body.file_id {
        let bytes = runtime::media::artifacts::staged(
            &streaming.launch.media_jobs,
            streaming.launch.outbound.transport.as_ref(),
            &i,
            id(&file)?,
        )
        .await?;
        if op == "edits" {
            duration = media::video_duration(&bytes)
                .and_then(|fact| gateway::meter::media_units(meter, fact))
                .filter(|n| *n <= 15)
                .ok_or(ErrorCode::InvalidInput)?;
            if body.duration.is_some_and(|n| n != duration) {
                return Err(ErrorCode::InvalidInput);
            }
        }
        input["video"] = json!({"url":format!("data:video/mp4;base64,{}",STANDARD.encode(bytes))});
    }
    if op != "edits" {
        input["duration"] = duration.into();
        input["resolution"] = format!("{height}p").into();
        if let Some(ratio) = body.aspect_ratio {
            input["aspect_ratio"] = ratio.into()
        }
    }
    let intent = begin(
        &streaming.launch,
        &i,
        meta,
        Request {
            operation,
            model: &body.model,
            meter,
            bound: (!ark).then_some(duration),
            voice: None,
            prompt: Some(&prompt),
        },
    )
    .await?;
    let task = intent.id;
    if let Some((job, client)) = intent.dispatch {
        submit(
            &streaming.launch.outbound.transport,
            &streaming.launch.media_jobs,
            &job,
            client,
            input,
        )
        .await?;
    }
    let record = streaming
        .launch
        .media_jobs
        .artifact(&i, task, false)
        .await?;
    Ok((StatusCode::ACCEPTED, Json(metadata(task, record))).into_response())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GrokVideo {
    model: String,
    prompt: String,
    duration: u32,
}

async fn grok_video(
    streaming: &MediaStream,
    i: &Invocation,
    mut headers: HeaderMap,
    body: GrokVideo,
) -> Result<Response> {
    if body.prompt.trim().is_empty()
        || body.prompt.len() > 8192
        || !(1..=15).contains(&body.duration)
    {
        return Err(ErrorCode::InvalidInput);
    }
    // Legacy clients omit the operation key and wait for the result. Both
    // interfaces retain the remote handle before handing work to the poller.
    headers
        .entry("idempotency-key")
        .or_insert_with(|| i.id.get().into());
    let meta = write_metadata(&headers, None, &(i.grant.get(), &body))?;
    let meter = spec(CallOperation::VideoDuration);
    let bound = meter
        .duration(u64::from(body.duration), 1)
        .ok_or(ErrorCode::InvalidInput)?;
    let intent = begin(
        &streaming.launch,
        i,
        meta,
        Request {
            operation: MediaOperation::GrokVideo,
            model: &body.model,
            meter,
            bound: Some(bound),
            voice: None,
            prompt: Some(&body.prompt),
        },
    )
    .await?;
    let id = intent.id;
    if let Some((job, client)) = intent.dispatch {
        let input = json!({"duration":body.duration,"prompt":body.prompt});
        submit(
            &streaming.launch.outbound.transport,
            &streaming.launch.media_jobs,
            &job,
            client,
            input,
        )
        .await?;
    }
    let wait = headers.get("prefer").is_none_or(|v| v != "respond-async");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    loop {
        let artifact = streaming.launch.media_jobs.artifact(i, id, false).await?;
        match artifact.state.as_str() {
            "settled" => {
                return download(
                    &streaming.launch.media_jobs,
                    &streaming.launch.outbound.transport,
                    &streaming.downloads,
                    i,
                    id,
                    "videos",
                )
                .await;
            }
            "running" if wait && tokio::time::Instant::now() < deadline => {
                sleep(Duration::from_millis(300)).await
            }
            "running" => {
                return Ok((StatusCode::ACCEPTED, Json(metadata(id, artifact))).into_response());
            }
            _ => return Err(ErrorCode::Upstream),
        }
    }
}

async fn submit(
    transport: &Option<Transport>,
    jobs: &storage::PgMediaJobs,
    job: &Job,
    client: Client,
    input: Value,
) -> Result<()> {
    let config = transport.as_ref().ok_or(ErrorCode::Unavailable)?;
    Ok(runtime::media::video::submit(jobs, &config.sealing, job, client, input).await?)
}

fn metadata(key: i64, a: storage::pg::production::Artifact) -> Value {
    let ark = a.operation == "seedance";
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
        if a.meter == MeterSpec::VIDEO {
            data["video"] = json!({"duration_ms":units,"url":format!("/v1/videos/{key}/content")});
        } else if ark {
            data["usage"] = json!({"completion_tokens":units});
            data["content"] =
                json!({"video_url":format!("/api/v3{}/{key}/content", api::http::media::SEEDANCE)});
        } else {
            data["video"] = json!({"duration":units,"resolution":resolution(a.meter),"url":format!("/v1/videos/{key}/content")});
        }
    }
    data
}

fn operation(path: &str) -> &'static str {
    if path.contains(api::http::media::SEEDANCE) {
        "seedance"
    } else {
        "videos"
    }
}

pub(super) async fn status(
    State((gate, jobs)): State<(
        super::super::inference::InvocationAccess,
        storage::PgMediaJobs,
    )>,
    auth: Credential,
    OriginalUri(uri): OriginalUri,
    Path(key): Path<i64>,
) -> Result<Json<Value>> {
    let i = auth.authenticate(&gate, "video_status", 240).await?;
    let a = jobs.artifact(&i, key, false).await?;
    if capability(&a.operation) != operation(uri.path()) {
        return Err(ErrorCode::NotFound);
    }
    Ok(Json(metadata(key, a)))
}
pub(super) async fn content(
    State((gate, jobs, transport, downloads)): State<(
        super::super::inference::InvocationAccess,
        storage::PgMediaJobs,
        Option<Transport>,
        crate::composition::Downloads,
    )>,
    auth: Credential,
    OriginalUri(uri): OriginalUri,
    Path(key): Path<i64>,
) -> Result<Response> {
    let i = auth.authenticate(&gate, "video_read", 60).await?;
    download(
        &jobs,
        &transport,
        &downloads,
        &i,
        key,
        operation(uri.path()),
    )
    .await
}
pub(super) async fn cancel(
    State((gate, outbound, jobs)): State<(
        super::super::inference::InvocationAccess,
        MediaClient,
        storage::PgMediaJobs,
    )>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let i = auth.authenticate(&gate, "seedance", 30).await?;
    let a = jobs.artifact(&i, key, false).await?;
    if a.operation != "seedance" {
        return Err(ErrorCode::NotFound);
    }
    if a.state == "released" {
        return Ok(StatusCode::NO_CONTENT);
    }
    let mut job = jobs.media_job(key).await?;
    let c = client(
        &outbound,
        &mut job.access,
        &job.model,
        "seedance",
        Some(&job.upstream),
    )
    .await?;
    let status = runtime::media::video::cancel(&jobs, &job, &c).await?;
    StatusCode::from_u16(status).map_err(|_| ErrorCode::Upstream)
}

pub(in crate::http) async fn understand(
    streaming: &MediaStream,
    gate: &super::super::inference::InvocationAccess,
    headers: &HeaderMap,
    auth: Credential,
    input: api::http::media::video::Read,
) -> Result<Response> {
    let i = auth.authenticate(gate, "video_read", 30).await?;
    let (file, prompt) = input.file_and_prompt()?;
    let _slot = streaming
        .downloads
        .0
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let bytes = runtime::media::artifacts::staged(
        &streaming.launch.media_jobs,
        streaming.launch.outbound.transport.as_ref(),
        &i,
        file,
    )
    .await?;
    let meta = write_metadata(headers, None, &(i.grant.get(), &input))?;
    let intent = begin(
        &streaming.launch,
        &i,
        meta,
        Request {
            operation: MediaOperation::VideoRead,
            model: &input.model,
            meter: spec(CallOperation::VideoRead),
            bound: None,
            voice: None,
            prompt: Some(prompt),
        },
    )
    .await?;
    if let Some((job, c)) = intent.dispatch {
        let sealing = &streaming
            .launch
            .outbound
            .transport
            .as_ref()
            .ok_or(ErrorCode::Unavailable)?
            .sealing;
        runtime::media::video::understand(
            &streaming.launch.media_jobs,
            sealing,
            &job,
            c,
            prompt,
            &bytes,
            input.max_output_tokens,
        )
        .await?;
    }
    drop(_slot);
    download(
        &streaming.launch.media_jobs,
        &streaming.launch.outbound.transport,
        &streaming.downloads,
        &i,
        intent.id,
        "video_read",
    )
    .await
}
