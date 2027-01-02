use super::{Error, Runtime, client, failure};
use gateway::media::jobs::Job;
use gateway::media::{Failure, ResultData, VideoSubmission};
use inference::media::VideoProtocol;
use providers::media::{
    self, Client,
    video::{self, Status, Submission},
};
use serde_json::Value;

async fn send(
    sealing: &crate::sealing::Sealer,
    job: &Job,
    client: Client,
    input: Value,
) -> Result<VideoSubmission, Failure> {
    match video::submit(
        policy::protocol(&job.operation, job.meter),
        &client,
        &job.operation,
        &job.upstream,
        input,
    )
    .await
    .map_err(failure)?
    {
        Submission::Accepted(id) => Ok(VideoSubmission::Accepted(id)),
        Submission::Immediate(reply) => Ok(VideoSubmission::Immediate(grok_output(
            sealing, job, &reply,
        ))),
    }
}

async fn submit(
    jobs: &storage::PgMediaJobs,
    sealing: &crate::sealing::Sealer,
    job: &Job,
    client: Client,
    input: Value,
) -> Result<(), Error> {
    gateway::MediaJobs::submit_video(jobs, job.claim.call, send(sealing, job, client, input))
        .await?
        .then_some(())
        .ok_or(Error::Upstream)
}

async fn cancel(jobs: &storage::PgMediaJobs, job: &Job, client: &Client) -> Result<u16, Error> {
    use gateway::media::VideoQueue as _;
    let remote = job.remote_id.as_deref().ok_or(Error::Conflict)?;
    let status = video::cancel(policy::protocol(&job.operation, job.meter), client, remote)
        .await
        .map_err(|_| Error::Upstream)?;
    if video::confirmed_cancel(status) {
        jobs.finish_media(job.claim, ResultData::Cancelled).await?;
    }
    Ok(status)
}

fn grok_output(sealing: &crate::sealing::Sealer, job: &Job, reply: &Value) -> ResultData<'static> {
    match providers::grok::video_result(&job.model, reply)
        .ok()
        .and_then(|(bytes, fact)| {
            gateway::meter::media_units(job.meter, fact).map(|units| (bytes, units))
        }) {
        Some((bytes, units)) => super::artifacts::output(
            sealing,
            job.claim.call.get(),
            units,
            "application/json",
            bytes,
        ),
        None => ResultData::Unknown,
    }
}
pub(super) async fn poll(
    app: &Runtime,
    job: &mut Job,
) -> Result<Option<ResultData<'static>>, Error> {
    let protocol = policy::protocol(&job.operation, job.meter);
    let c = client(
        &app.config,
        &app.sealing,
        &app.routes,
        &mut job.access,
        &job.model,
        policy::poll_capability(protocol),
        Some(&job.upstream),
    )
    .await?;
    let remote = job.remote_id.as_deref().ok_or(Error::Conflict)?;
    match video::query(protocol, &c, remote)
        .await
        .map_err(|_| Error::Upstream)?
    {
        Status::Rejected => Ok(Some(ResultData::Rejected)),
        Status::Complete(reply) if protocol == VideoProtocol::Grok => {
            Ok(Some(grok_output(&app.sealing, job, &reply)))
        }
        Status::Complete(reply) => {
            let _permit = app.downloads.try_acquire().map_err(|_| Error::Capacity)?;
            let bytes = video::artifact(protocol, &c, &reply)
                .await
                .map_err(|_| Error::Upstream)?;
            let Some(duration) = media::video_duration(&bytes) else {
                return Ok(Some(ResultData::Unknown));
            };
            let Some(units) = gateway::media::video::output_units(
                job.meter,
                duration,
                video::resolution(&reply),
                video::completion_tokens(&reply),
            ) else {
                return Ok(Some(ResultData::Unknown));
            };
            Ok(Some(super::artifacts::output(
                &app.sealing,
                job.claim.call.get(),
                units,
                "video/mp4",
                bytes,
            )))
        }
        Status::Pending => Ok(None),
    }
}

async fn understand(
    jobs: &storage::PgMediaJobs,
    sealing: &crate::sealing::Sealer,
    job: &Job,
    client: Client,
    prompt: &str,
    video: &[u8],
    max_tokens: Option<u32>,
) -> Result<(), Error> {
    let result = async {
        if !gateway::media::video::allowed_tokens(max_tokens, job.ceiling) {
            return Err(Failure::NotSent);
        }
        let (measured, mut reply) =
            video::understand(&client, &job.upstream, prompt, video, max_tokens)
                .await
                .map_err(failure)?;
        let usage = gateway::media::video::response_usage(measured).ok_or(Failure::Unknown)?;
        reply["id"] = job.claim.call.get().to_string().into();
        reply["model"] = job.model.clone().into();
        let data = serde_json::to_vec(&reply).map_err(|_| Failure::Unknown)?;
        let sealed = sealing
            .seal_artifact(job.claim.call.get(), data)
            .map_err(|_| Failure::Unknown)?;
        Ok(ResultData::Response { usage, sealed })
    }
    .await;
    super::artifacts::complete(jobs, job, result).await
}

use super::{
    admission::{self, MediaLaunch, Request, begin},
    artifacts,
};
use application::video::{Generate, Generated, Read};
use application::write::WriteMeta;
use gateway::{
    chat::Invocation,
    media::{
        Delivery,
        admission::MediaOperation,
        video::{self as policy, Cancel, Plan},
    },
    meter::{CallOperation, spec},
};
use tokio::time::{Duration, Instant, sleep};

impl MediaLaunch {
    pub(super) async fn download(
        &self,
        i: &Invocation,
        id: i64,
        operation: &str,
    ) -> Result<(String, Vec<u8>), Error> {
        let _permit = self.downloads.try_acquire().map_err(|_| Error::Capacity)?;
        artifacts::get(
            &self.media_jobs,
            self.outbound.transport.as_ref(),
            i,
            id,
            operation,
        )
        .await
    }
}

impl Generate for MediaLaunch {
    async fn understand(
        &self,
        i: &Invocation,
        meta: Result<WriteMeta, Error>,
        input: Read,
    ) -> Result<(String, Vec<u8>), Error> {
        let slot = self
            .downloads
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Capacity)?;
        let transport = self.outbound.transport.as_ref();
        let bytes = artifacts::staged(&self.media_jobs, transport, i, input.file).await?;
        let intent = begin(
            self,
            i,
            meta?,
            Request {
                operation: MediaOperation::VideoRead,
                model: &input.model,
                meter: spec(CallOperation::VideoRead),
                bound: None,
                voice: None,
                prompt: Some(&input.prompt),
            },
        )
        .await?;
        if let Some(dispatch) = intent.dispatch {
            crate::run_tracked(&self.tasks, async move {
                let _slot = slot;
                understand(
                    &dispatch.jobs,
                    &dispatch.sealing,
                    &dispatch.job,
                    dispatch.client,
                    &input.prompt,
                    &bytes,
                    input.max_output_tokens,
                )
                .await
            })
            .await?;
        } else {
            drop(slot);
        }
        self.download(i, intent.id, "video_read").await
    }

    async fn generate(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        model: String,
        mut plan: Plan,
        wait: bool,
    ) -> Result<Generated, Error> {
        let grok = matches!(plan.operation, MediaOperation::GrokVideo);
        let slot = (!grok)
            .then(|| {
                self.downloads
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| Error::Capacity)
            })
            .transpose()?;
        let transport = self.outbound.transport.as_ref();
        let file = if let Some(id) = plan.file {
            let bytes = artifacts::staged(&self.media_jobs, transport, i, id).await?;
            plan.measure(|| media::video_duration(&bytes))
                .ok_or(Error::Invalid)?;
            Some(bytes)
        } else {
            None
        };
        let intent = begin(
            self,
            i,
            meta,
            Request {
                operation: plan.operation,
                model: &model,
                meter: plan.meter,
                bound: plan.bound,
                voice: None,
                prompt: Some(&plan.prompt),
            },
        )
        .await?;
        let id = intent.id;
        let _slot = if let Some(dispatch) = intent.dispatch {
            crate::run_tracked(&self.tasks, async move {
                let input =
                    video::encode(plan.input, &plan.prompt, plan.height, plan.duration, file);
                submit(
                    &dispatch.jobs,
                    &dispatch.sealing,
                    &dispatch.job,
                    dispatch.client,
                    input,
                )
                .await?;
                Ok(slot)
            })
            .await?
        } else {
            slot
        };
        let deadline = Instant::now() + policy::SYNC_TIMEOUT;
        loop {
            let artifact = self.media_jobs.artifact(i, id, false).await?.status;
            match artifact.delivery(wait && Instant::now() < deadline) {
                Delivery::Wait => sleep(Duration::from_millis(300)).await,
                Delivery::Accepted => return Ok(Generated::Accepted(id, artifact)),
                Delivery::Content => {
                    let (mime, data) = self.download(i, id, "videos").await?;
                    return Ok(Generated::Content(mime, data));
                }
                Delivery::Failed => return Err(Error::Upstream),
            }
        }
    }

    async fn status(
        &self,
        i: &Invocation,
        id: i64,
        operation: &str,
    ) -> Result<policy::Status, Error> {
        let artifact = self.media_jobs.artifact(i, id, false).await?.status;
        if !artifact.belongs_to(operation) {
            return Err(Error::Missing);
        }
        Ok(artifact)
    }

    async fn cancel(&self, i: &Invocation, id: i64) -> Result<u16, Error> {
        let a = self.media_jobs.artifact(i, id, false).await?.status;
        match a.cancellation() {
            Cancel::Missing => return Err(Error::Missing),
            Cancel::Released => return Ok(204),
            Cancel::Request => {}
        }
        let mut job = self.media_jobs.media_job(id).await?;
        let c = admission::client(
            &self.outbound,
            &mut job.access,
            &job.model,
            "seedance",
            Some(&job.upstream),
        )
        .await?;
        let jobs = self.media_jobs.clone();
        crate::run_tracked(&self.tasks, async move { cancel(&jobs, &job, &c).await }).await
    }
}
