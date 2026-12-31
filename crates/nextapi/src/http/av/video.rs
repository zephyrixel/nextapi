use super::*;
use ::inference::MediaMeasurement;
use base64::{Engine, engine::general_purpose::STANDARD};
use tokio::time::{Duration, sleep, timeout};
const ARK: &str = "/api/v3/contents/generations/tasks";

pub(super) async fn upload(
    State(app): State<Services>,
    headers: HeaderMap,
    auth: Credential,
    mut form: Multipart,
) -> Result<Json<Value>> {
    let i = auth.authenticate(&app, "video_upload", 12).await?;
    let _permit = app
        .downloads
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let mut purpose = None;
    let mut file = None;
    timeout(Duration::from_secs(60), async {
        while let Some(field) = form
            .next_field()
            .await
            .map_err(|_| ErrorCode::InvalidInput)?
        {
            match field.name() {
                Some("purpose") if purpose.is_none() => {
                    purpose = Some(field.text().await.map_err(|_| ErrorCode::InvalidInput)?)
                }
                Some("file") if file.is_none() && field.content_type() == Some("video/mp4") => {
                    file = Some(field.bytes().await.map_err(|_| ErrorCode::InvalidInput)?)
                }
                _ => return Err(ErrorCode::InvalidInput),
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| ErrorCode::Timeout)??;
    let data = file
        .filter(|f| {
            f.len() <= media::VIDEO_LIMIT
                && matches!(media::video_duration(f),
                    Some(MediaMeasurement::Elapsed { ticks, ticks_per_second })
                        if ticks <= 120 * ticks_per_second)
        })
        .ok_or(ErrorCode::InvalidInput)?;
    if purpose.as_deref() != Some("user_data") {
        return Err(ErrorCode::InvalidInput);
    }
    let mut cmd = command(
        i.user.get(),
        &headers,
        "stage_video",
        None,
        &(i.grant.get(), digest(&data)),
    )?;
    cmd.target = Some(i.id.get());
    let sealed = app
        .integrations()
        .ok_or(ErrorCode::Unsatisfied)?
        .seal(format!("video/{}", i.id.get()).as_bytes(), data.to_vec())?;
    let task = app.store.stage_video(cmd, &i, sealed).await?;
    Ok(Json(
        json!({"id":task.to_string(),"object":"file","purpose":"user_data","bytes":data.len()}),
    ))
}

pub(super) async fn delete_file(
    State(app): State<Services>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<Json<Value>> {
    let i = auth.authenticate(&app, "video_upload", 12).await?;
    app.store.delete_video(&i, key).await?;
    Ok(Json(json!({"id":key.to_string(),"deleted":true})))
}

async fn staged(app: &Services, i: &Invocation, key: i64) -> Result<Vec<u8>> {
    let mut data = app.store.video_file(i, key).await?;
    Ok(app
        .integrations()
        .ok_or(ErrorCode::Unsatisfied)?
        .open(format!("video/{key}").as_bytes(), &mut data)?
        .to_vec())
}

pub(super) async fn file(
    State(app): State<Services>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<Response> {
    let i = auth.authenticate(&app, "video_read", 60).await?;
    let _permit = app
        .downloads
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    Ok((
        [
            ("content-type", "video/mp4"),
            ("cache-control", "private, no-store"),
        ],
        staged(&app, &i, key).await?,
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
    State(app): State<Services>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    auth: Credential,
    Json(body): Json<Value>,
) -> Result<Response> {
    let i = auth.authenticate(&app, "videos", 30).await?;
    if uri.path().ends_with("/videos/generations") && uses_grok(&app, &i).await? {
        let request = serde_json::from_value(body).map_err(|_| ErrorCode::InvalidInput)?;
        return grok_video(&app, &i, headers, request).await;
    }
    let body: Video = serde_json::from_value(body).map_err(|_| ErrorCode::InvalidInput)?;
    let op = match uri.path().rsplit('/').next() {
        Some("tasks") => "seedance",
        Some("edits") => "edits",
        Some("extensions") => "extensions",
        _ => "generations",
    };
    let (prompt, height, mut duration) = body.validate(op)?;
    let cmd = command(
        i.user.get(),
        &headers,
        "generate_video",
        None,
        &(i.grant.get(), op, &body),
    )?;
    let _permit = app
        .downloads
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
        let bytes = staged(&app, &i, id(&file)?).await?;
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
        &app,
        &i,
        cmd,
        Request {
            operation: op,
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
        submit(&app, &job, client, input).await?;
    }
    let record = app.store.artifact(&i, task, false).await?;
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
    app: &Services,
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
    let cmd = command(
        i.user.get(),
        &headers,
        "grok_video",
        None,
        &(i.grant.get(), &body),
    )?;
    let meter = spec(CallOperation::VideoDuration);
    let bound = meter
        .duration(u64::from(body.duration), 1)
        .ok_or(ErrorCode::InvalidInput)?;
    let intent = begin(
        app,
        i,
        cmd,
        Request {
            operation: "generations",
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
        submit(app, &job, client, input).await?;
    }
    let wait = headers.get("prefer").is_none_or(|v| v != "respond-async");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    loop {
        let artifact = app.store.artifact(i, id, false).await?;
        match artifact.state.as_str() {
            "settled" => return download(app, i, id, "videos").await,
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

async fn submit(app: &Services, job: &Job, client: Client, mut input: Value) -> Result<()> {
    let ark = job.operation == "seedance";
    let path = if ark {
        ARK.to_owned()
    } else {
        format!("/v1/videos/{}", job.operation)
    };
    input["model"] = json!(job.upstream);
    let result =
        async { media::json(client.request(Method::POST, &path)?.json(&input)).await }.await;
    let reply = match result {
        Ok(reply) => reply,
        Err(error) => return failed(app, job.id, error).await,
    };
    if rejected(&reply) {
        return failed(app, job.id, Failure::Rejected).await;
    }
    let remote = if ark { "id" } else { "request_id" };
    if job.meter == MeterSpec::VIDEO && reply.get(remote).is_none() {
        return publish_grok(app, job, &reply).await;
    }
    match media::handle(&reply[remote]) {
        Ok(handle) => app
            .media_jobs
            .handoff(gateway::AcceptedJob {
                call: job.id.try_into()?,
                remote: handle,
            })
            .await
            .map_err(Into::into),
        Err(error) => failed(app, job.id, error).await,
    }
}

fn rejected(reply: &Value) -> bool {
    matches!(
        reply["status"].as_str(),
        Some("failed" | "cancelled" | "canceled" | "expired")
    )
}

async fn publish_grok(app: &Services, job: &Job, reply: &Value) -> Result<()> {
    match providers::grok::video_result(&job.model, reply)
        .ok()
        .and_then(|(bytes, fact)| {
            gateway::meter::media_units(job.meter, fact).map(|units| (bytes, units))
        }) {
        Some((bytes, units)) => publish(app, job, units, "application/json", bytes).await,
        None => {
            app.store
                .finish_media(job.id, job.claim, ResultData::Unknown)
                .await?;
            Ok(())
        }
    }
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
            data["content"] = json!({"video_url":format!("{ARK}/{key}/content")});
        } else {
            data["video"] = json!({"duration":units,"resolution":resolution(a.meter),"url":format!("/v1/videos/{key}/content")});
        }
    }
    data
}

fn resolution(meter: MeterSpec) -> Option<String> {
    match meter.dimension() {
        Dimension::Video { height } => Some(format!("{height}p")),
        _ => None,
    }
}

fn operation(path: &str) -> &'static str {
    if path.contains(SEEDANCE) {
        "seedance"
    } else {
        "videos"
    }
}

pub(super) async fn status(
    State(app): State<Services>,
    auth: Credential,
    OriginalUri(uri): OriginalUri,
    Path(key): Path<i64>,
) -> Result<Json<Value>> {
    let i = auth.authenticate(&app, "video_status", 240).await?;
    let a = app.store.artifact(&i, key, false).await?;
    if capability(&a.operation) != operation(uri.path()) {
        return Err(ErrorCode::NotFound);
    }
    Ok(Json(metadata(key, a)))
}
pub(super) async fn content(
    State(app): State<Services>,
    auth: Credential,
    OriginalUri(uri): OriginalUri,
    Path(key): Path<i64>,
) -> Result<Response> {
    let i = auth.authenticate(&app, "video_read", 60).await?;
    download(&app, &i, key, operation(uri.path())).await
}
pub(super) async fn cancel(
    State(app): State<Services>,
    auth: Credential,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let i = auth.authenticate(&app, "seedance", 30).await?;
    let a = app.store.artifact(&i, key, false).await?;
    if a.operation != "seedance" {
        return Err(ErrorCode::NotFound);
    }
    if a.state == "released" {
        return Ok(StatusCode::NO_CONTENT);
    }
    let mut job = app.store.media_job(key).await?;
    let handle = job.remote_id.as_deref().ok_or(ErrorCode::Conflict)?;
    let c = client(
        &app,
        &mut job.access,
        &job.model,
        "seedance",
        Some(&job.upstream),
    )
    .await?;
    let request = c
        .request(Method::DELETE, &format!("{ARK}/{handle}"))
        .map_err(|_| ErrorCode::Upstream)?;
    let reply = media::send(request)
        .await
        .map_err(|_| ErrorCode::Upstream)?;
    if reply.status() == StatusCode::NO_CONTENT {
        app.store
            .finish_media(key, job.claim, ResultData::Rejected)
            .await?;
    }
    Ok(reply.status())
}

async fn poll(app: &Services, job: &mut Job) -> Result<()> {
    let ark = job.operation == "seedance";
    let grok = job.meter == MeterSpec::VIDEO;
    let c = client(
        app,
        &mut job.access,
        &job.model,
        if grok {
            "video"
        } else {
            capability(&job.operation)
        },
        Some(&job.upstream),
    )
    .await?;
    let remote = job.remote_id.as_deref().ok_or(ErrorCode::Conflict)?;
    let path = if ark {
        format!("{ARK}/{remote}")
    } else {
        format!("/v1/videos/{remote}")
    };
    let reply = media::json(
        c.request(Method::GET, &path)
            .map_err(|_| ErrorCode::Upstream)?,
    )
    .await
    .map_err(|_| ErrorCode::Upstream)?;
    match reply["status"].as_str() {
        _ if rejected(&reply) => {
            app.store
                .finish_media(job.id, job.claim, ResultData::Rejected)
                .await?;
        }
        Some("done" | "completed" | "succeeded") if grok => publish_grok(app, job, &reply).await?,
        Some("done" | "completed" | "succeeded") => {
            let _permit = app
                .downloads
                .try_acquire()
                .map_err(|_| ErrorCode::Capacity)?;
            let bytes = c
                .video(&reply, ark)
                .await
                .map_err(|_| ErrorCode::Upstream)?;
            let Some(duration) = media::video_duration(&bytes) else {
                return app
                    .store
                    .finish_media(job.id, job.claim, ResultData::Unknown)
                    .await
                    .map_err(Into::into);
            };
            let units = if ark {
                reply["usage"]["completion_tokens"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
            } else {
                let video = &reply["video"];
                if video["resolution"]
                    .as_str()
                    .is_some_and(|s| Some(s) != resolution(job.meter).as_deref())
                {
                    None
                } else {
                    gateway::meter::media_units(job.meter, duration)
                }
            };
            publish(app, job, units.unwrap_or_default(), "video/mp4", bytes).await?;
        }
        _ => app.store.defer_media(job).await?,
    }
    Ok(())
}
pub(crate) async fn worker(app: Services) {
    while !app.shutdown.is_cancelled() {
        if let Ok(Some((key, claim))) = app.store.poll_media(None).await {
            if let Ok(mut job) = app.store.media_job(key).await
                && job.claim == claim
                && !matches!(
                    timeout(Duration::from_secs(80), poll(&app, &mut job)).await,
                    Ok(Ok(()))
                )
            {
                let _ = app.store.defer_media(&job).await;
            }
        } else {
            tokio::select! {_=app.shutdown.cancelled()=>break,_=sleep(Duration::from_secs(2))=>{}}
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct Read {
    model: String,
    input: Vec<Turn>,
    max_output_tokens: Option<u32>,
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

pub(in crate::http) async fn read(
    app: &Services,
    headers: &HeaderMap,
    auth: Credential,
    input: Read,
) -> Result<Response> {
    let i = auth.authenticate(app, "video_read", 30).await?;
    let [turn] = input.input.as_slice() else {
        return Err(ErrorCode::InvalidInput);
    };
    if turn.role != "user" || turn.content.len() != 2 {
        return Err(ErrorCode::InvalidInput);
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
        .filter(|s| !s.trim().is_empty() && s.len() <= 8192)
        .ok_or(ErrorCode::InvalidInput)?;
    let _slot = app
        .downloads
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let bytes = staged(app, &i, file.ok_or(ErrorCode::InvalidInput)?).await?;
    let cmd = command(
        i.user.get(),
        headers,
        "video_read",
        None,
        &(i.grant.get(), &input),
    )?;
    let intent = begin(
        app,
        &i,
        cmd,
        Request {
            operation: "video_read",
            model: &input.model,
            meter: spec(CallOperation::VideoRead),
            bound: None,
            voice: None,
            prompt: Some(prompt),
        },
    )
    .await?;
    if let Some((job, c)) = intent.dispatch {
        let result=async{
            let mut payload=json!({"model":job.upstream,"store":false,"input":[{"role":"user","content":[
                {"type":"input_text","text":prompt},{"type":"input_file","filename":"video.mp4",
                    "file_data":format!("data:video/mp4;base64,{}",STANDARD.encode(bytes))}]}]});
            if let Some(n)=input.max_output_tokens{
                if n==0||i64::from(n)>i64::from(job.ceiling){return Err(Failure::NotSent)}
                payload["max_output_tokens"]=n.into()
            }
            let mut reply=media::json(c.request(Method::POST,"/v1/responses")?.json(&payload)).await?;
            if reply["status"]!="completed"||reply["output"].as_array().is_none_or(Vec::is_empty){return Err(Failure::Unknown)}
            let usage=&reply["usage"];
            let count=|v:&Value|v.as_u64().and_then(|n|u32::try_from(n).ok()).ok_or(Failure::Unknown);
            let input=count(&usage["input_tokens"])?;
            let total=count(&usage["total_tokens"])?;
            if input.checked_add(count(&usage["output_tokens"])?)!=Some(total){return Err(Failure::Unknown)}
            let cached_input=usage["input_tokens_details"].get("cached_tokens").map(count).transpose()?;
            if cached_input.is_some_and(|n|n>input){return Err(Failure::Unknown)}
            let evidence=gateway::chat::Usage{total,input:Some(input),cached_input,cache_written:None,tier:None};
            reply["id"]=job.id.to_string().into();
            reply["model"]=job.model.clone().into();
            let data=serde_json::to_vec(&reply).map_err(|_|Failure::Unknown)?;
            Ok((evidence,data))
        }.await;
        match result {
            Ok((usage, data)) => {
                let sealed = app
                    .integrations()
                    .ok_or(ErrorCode::Unavailable)?
                    .seal(format!("media/{}", job.id).as_bytes(), data)?;
                app.store
                    .finish_media(job.id, 0, ResultData::Response { usage, sealed })
                    .await?;
            }
            Err(error) => failed(app, job.id, error).await?,
        }
    }
    drop(_slot);
    download(app, &i, intent.id, "video_read").await
}
