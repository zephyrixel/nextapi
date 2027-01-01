use super::*;
use crate::http::inference::{InvocationCredential as _, LiveCalls};
use axum::extract::ws::WebSocketUpgrade;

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
    let invocation = auth.authenticate(&gate, "realtime", 10).await?;
    if uses_grok(&launch.catalog, &invocation).await? {
        if options.seconds.is_some() {
            return Err(ErrorCode::InvalidInput);
        }
        return super::grok::voice(engine, tasks, auth, invocation, options.model, ws).await;
    }
    let seconds =
        gateway::media::realtime::limit(options.seconds).ok_or(ErrorCode::InvalidInput)?;
    let meta = write_metadata(&headers, None, &(invocation.grant.get(), &options))?;
    Ok(api::http::media::realtime::upgrade(
        ws,
        tasks.clone(),
        move |input| async move {
            let request = Request {
                operation: MediaOperation::Realtime,
                model: &options.model,
                meter: spec(CallOperation::VoiceSession),
                bound: Some(seconds),
                voice: None,
                prompt: None,
            };
            let Intent {
                dispatch: Some((job, client)),
                ..
            } = begin(&launch, &invocation, meta, request).await.ok()?
            else {
                return None;
            };
            Some(runtime::media::realtime::start(
                tasks,
                launch.media_jobs,
                job,
                client,
                seconds,
                shutdown,
                input,
            ))
        },
    ))
}
