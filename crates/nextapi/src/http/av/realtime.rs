//! Realtime is metered in connected seconds. Neither peer can terminate the
//! accounting task by closing the WebSocket or by repeating a final event.
use super::*;
use crate::http::inference::InvocationCredential as _;
use crate::http::inference::LiveCalls;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use futures_util::{SinkExt, StreamExt};
use tokio::time::{Duration, Instant, interval, timeout};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message as Frame,
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};

const LIMIT: usize = 256 * 1024;
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Session {
    model: String,
    seconds: Option<u32>,
}

pub(super) async fn connect(
    State((
        LiveCalls {
            engine,
            gate,
            tasks,
            shutdown,
        },
        launch,
    )): State<(LiveCalls, MediaLaunch)>,
    headers: HeaderMap,
    auth: Credential,
    ws: WebSocketUpgrade,
    Query(options): Query<Session>,
) -> Result<Response> {
    let i = auth.authenticate(&gate, "realtime", 10).await?;
    if uses_grok(&launch.catalog, &i).await? {
        if options.seconds.is_some() {
            return Err(ErrorCode::InvalidInput);
        }
        return super::grok::voice(engine, tasks, auth, i, options.model, ws).await;
    }
    let seconds = options.seconds.unwrap_or(300);
    if !(1..=1800).contains(&seconds) {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = invocation_command(&i, &headers, "realtime", None, &(i.grant.get(), &options))?;
    let task = tasks.token();
    Ok(ws
        .max_message_size(LIMIT)
        .max_frame_size(LIMIT)
        .on_upgrade(move |mut socket| async move {
            let _task = task;
            let req = Request {
                operation: "realtime",
                model: &options.model,
                meter: spec(CallOperation::VoiceSession),
                bound: Some(seconds),
                voice: None,
                prompt: None,
            };
            let Ok(Intent {
                dispatch: Some((job, client)),
                ..
            }) = begin(&launch, &i, cmd, req).await
            else {
                return;
            };
            let Ok(claim) = job.poll_claim() else { return };
            let mut remote = match upstream(&client, &job.upstream).await {
                Ok(stream) => stream,
                Err(err) => {
                    let _ = failed(&launch.media_jobs, job.id, err).await;
                    return;
                }
            };
            let start = Instant::now();
            let limit = Duration::from_secs(u64::from(seconds));
            let _ = timeout(
                limit,
                relay(&launch.media_jobs, &shutdown, &i, &mut socket, &mut remote),
            )
            .await;
            drop(remote);
            let nanos = start.elapsed().min(limit).as_nanos() as u64;
            let Some(elapsed) = job.meter.duration(nanos, 1_000_000_000) else {
                let _ = launch
                    .media_jobs
                    .finish_media(claim, ResultData::Unknown)
                    .await;
                return;
            };
            if launch
                .media_jobs
                .finish_media(claim, ResultData::Session(elapsed.max(1)))
                .await
                .is_err()
            {
                eprintln!("voice session awaiting reconciliation")
            }
        }))
}
type Remote = WebSocketStream<reqwest::Upgraded>;
async fn upstream(client: &Client, model: &str) -> media::Result<Remote> {
    let key = generate_key();
    let response = client
        .request(Method::GET, "/v1/realtime")?
        .query(&[("model", model)])
        .version(reqwest::Version::HTTP_11)
        .header("connection", "Upgrade")
        .header("upgrade", "websocket")
        .header("sec-websocket-version", "13")
        .header("sec-websocket-key", &key)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(|_| Failure::NotSent)?;
    if response.status() != StatusCode::SWITCHING_PROTOCOLS {
        return Err(Failure::Rejected);
    }
    if response
        .headers()
        .get("sec-websocket-accept")
        .is_none_or(|s| s.as_bytes() != derive_accept_key(key.as_bytes()).as_bytes())
    {
        return Err(Failure::Unknown);
    }
    let stream = response.upgrade().await.map_err(|_| Failure::Unknown)?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(LIMIT))
        .max_frame_size(Some(LIMIT));
    Ok(WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await)
}

// Accept audio-buffer control and a small explicit session shape only.
// Downstream cannot select another model, custom voice or tool endpoint.
fn input(raw: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let name = v["type"].as_str()?;
    Some(match name {
        "input_audio_buffer.append" => json!({"type":name,"audio":v["audio"].as_str()?}),
        "input_audio_buffer.commit"
        | "input_audio_buffer.clear"
        | "response.create"
        | "response.cancel" => json!({"type":name}),
        "session.update" => {
            let voice = v["session"]["voice"].as_str()?;
            if !matches!(
                voice,
                "ara" | "rex" | "sal" | "eve" | "leo" | "Ara" | "Rex" | "Sal" | "Eve" | "Leo"
            ) {
                return None;
            }
            json!({"type":name,"session":{"voice":voice}})
        }
        _ => return None,
    })
}
async fn relay(
    jobs: &storage::PgMediaJobs,
    shutdown: &tokio_util::sync::CancellationToken,
    i: &Invocation,
    local: &mut WebSocket,
    remote: &mut Remote,
) {
    let mut check = interval(Duration::from_secs(15));
    loop {
        tokio::select! {
            _=shutdown.cancelled()=>break,
            _=check.tick()=>if jobs.media_job(i.id.get()).await.is_err(){break},
            msg=local.recv()=>match msg{
                Some(Ok(Message::Text(raw)))=>{
                    let Some(event)=input(raw.as_str()) else{break};
                    if remote.send(Frame::text(event.to_string())).await.is_err(){break}
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_)))=>continue,
                _=>break
            },
            msg=remote.next()=>match msg{
                Some(Ok(Frame::Text(raw)))=>{
                    let Ok(v)=serde_json::from_str::<Value>(&raw) else{break};
                    if v["type"].as_str().is_none_or(|kind|kind=="error"){break}
                    if local.send(Message::Text(raw.to_string().into())).await.is_err(){break}
                }
                Some(Ok(Frame::Ping(_) | Frame::Pong(_)))=>continue,
                _=>break
            }
        }
    }
}
