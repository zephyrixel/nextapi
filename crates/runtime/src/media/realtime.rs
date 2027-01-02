use super::failure;
use gateway::media::jobs::Job;
use gateway::{
    invoke::delivery::DeliveryError,
    media::{ResultData, VideoQueue, realtime},
};
use providers::media::Client;
use storage::PgMediaJobs;
use tokio::{
    sync::mpsc,
    time::{Duration, Instant, interval, timeout},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub fn start(
    tasks: TaskTracker,
    jobs: PgMediaJobs,
    job: Job,
    client: Client,
    seconds: u32,
    shutdown: CancellationToken,
    mut input: mpsc::Receiver<String>,
) -> mpsc::Receiver<Result<Vec<u8>, DeliveryError>> {
    let (output, replies) = mpsc::channel(8);
    tasks.spawn(async move {
        let Ok(claim) = job.poll_claim() else { return };
        let result = match providers::media::realtime::connect(&client, &job.upstream).await {
            Ok(mut remote) => {
                let start = Instant::now();
                let mut check = interval(Duration::from_secs(15));
                let _ = timeout(Duration::from_secs(seconds.into()), async {
                    loop {
                        tokio::select! {
                            _ = shutdown.cancelled() => break,
                            _ = output.closed() => break,
                            _ = check.tick() => if jobs.media_job(job.id).await.is_err() { break },
                            frame = input.recv() => {
                                let Some(frame) = frame else { break };
                                if remote.send(&frame).await.is_none() { break }
                            }
                            frame = remote.next() => {
                                let Some(frame) = frame else { break };
                                if output.try_send(Ok(frame)).is_err() { break }
                            }
                        }
                    }
                })
                .await;
                drop(remote);
                realtime::usage(job.meter, start.elapsed(), seconds)
                    .map_or(ResultData::Unknown, ResultData::Session)
            }
            Err(err) => failure(err).into(),
        };
        if jobs.finish_media(claim, result).await.is_err() {
            eprintln!("voice session awaiting reconciliation");
        }
    });
    replies
}

use super::admission::{MediaLaunch, Request, begin};
use gateway::{
    media::admission::MediaOperation,
    meter::{CallOperation, spec},
};

#[derive(Clone)]
pub struct Realtime {
    pub launch: MediaLaunch,
    pub tasks: TaskTracker,
    pub shutdown: CancellationToken,
}
impl Realtime {
    pub async fn connect(
        self,
        i: gateway::chat::Invocation,
        meta: application::write::WriteMeta,
        model: String,
        seconds: u32,
        input: mpsc::Receiver<String>,
    ) -> Option<mpsc::Receiver<Result<Vec<u8>, DeliveryError>>> {
        let request = Request {
            operation: MediaOperation::Realtime,
            model: &model,
            meter: spec(CallOperation::VoiceSession),
            bound: Some(seconds),
            voice: None,
            prompt: None,
        };
        let (job, client) = begin(&self.launch, &i, meta, request)
            .await
            .ok()?
            .dispatch?;
        Some(start(
            self.tasks,
            self.launch.media_jobs,
            job,
            client,
            seconds,
            self.shutdown,
            input,
        ))
    }
}
