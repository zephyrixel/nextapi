use super::{Error, Runtime, client, failure};
use gateway::media::{Failure, ResultData, VideoSubmission, admission::capability};
use ledger::MeterSpec;
use providers::media::{
    self, Client,
    video::{self, Status, Submission, Video},
};
use serde_json::Value;
use storage::pg::production::Job;

fn protocol(job: &Job) -> Video {
    if job.operation == "seedance" {
        Video::Seedance
    } else if job.meter == MeterSpec::VIDEO {
        Video::Grok
    } else {
        Video::Standard
    }
}

async fn send(
    sealing: &crate::sealing::Sealer,
    job: &Job,
    client: Client,
    input: Value,
) -> Result<VideoSubmission, Failure> {
    match protocol(job)
        .submit(&client, &job.operation, &job.upstream, input)
        .await
        .map_err(failure)?
    {
        Submission::Accepted(id) => Ok(VideoSubmission::Accepted(id)),
        Submission::Immediate(reply) => Ok(VideoSubmission::Immediate(grok_output(
            sealing, job, &reply,
        ))),
    }
}

pub async fn submit(
    jobs: &storage::PgMediaJobs,
    sealing: &crate::sealing::Sealer,
    job: &Job,
    client: Client,
    input: Value,
) -> Result<(), Error> {
    gateway::MediaJobs::submit_video(
        jobs,
        job.poll_claim()?.call,
        send(sealing, job, client, input),
    )
    .await?
    .then_some(())
    .ok_or(Error::Upstream)
}

pub async fn cancel(jobs: &storage::PgMediaJobs, job: &Job, client: &Client) -> Result<u16, Error> {
    use gateway::media::VideoQueue as _;
    let remote = job.remote_id.as_deref().ok_or(Error::Conflict)?;
    let status = protocol(job)
        .cancel(client, remote)
        .await
        .map_err(|_| Error::Upstream)?;
    if Video::confirmed_cancel(status) {
        jobs.finish_media(job.poll_claim()?, ResultData::Cancelled)
            .await?;
    }
    Ok(status)
}

fn grok_output(sealing: &crate::sealing::Sealer, job: &Job, reply: &Value) -> ResultData<'static> {
    match providers::grok::video_result(&job.model, reply)
        .ok()
        .and_then(|(bytes, fact)| {
            gateway::meter::media_units(job.meter, fact).map(|units| (bytes, units))
        }) {
        Some((bytes, units)) => {
            super::artifacts::output(sealing, job.id, units, "application/json", bytes)
        }
        None => ResultData::Unknown,
    }
}
pub(super) async fn poll(
    app: &Runtime,
    job: &mut Job,
) -> Result<Option<ResultData<'static>>, Error> {
    let grok = job.meter == MeterSpec::VIDEO;
    let c = client(
        &app.config,
        &app.sealing,
        &app.routes,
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
    let remote = job.remote_id.as_deref().ok_or(Error::Conflict)?;
    let protocol = protocol(job);
    match protocol
        .query(&c, remote)
        .await
        .map_err(|_| Error::Upstream)?
    {
        Status::Rejected => Ok(Some(ResultData::Rejected)),
        Status::Complete(reply) if grok => Ok(Some(grok_output(&app.sealing, job, &reply))),
        Status::Complete(reply) => {
            let _permit = app.downloads.try_acquire().map_err(|_| Error::Capacity)?;
            let bytes = protocol
                .artifact(&c, &reply)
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
                job.id,
                units,
                "video/mp4",
                bytes,
            )))
        }
        Status::Pending => Ok(None),
    }
}

pub async fn understand(
    jobs: &storage::PgMediaJobs,
    sealing: &crate::sealing::Sealer,
    job: &Job,
    client: Client,
    prompt: &str,
    video: &[u8],
    max_tokens: Option<u32>,
) -> Result<(), Error> {
    let result = async {
        if max_tokens.is_some_and(|n| n == 0 || i64::from(n) > i64::from(job.ceiling)) {
            return Err(Failure::NotSent);
        }
        let (measured, mut reply) =
            video::understand(&client, &job.upstream, prompt, video, max_tokens)
                .await
                .map_err(failure)?;
        let usage = gateway::media::video::response_usage(measured).ok_or(Failure::Unknown)?;
        reply["id"] = job.id.to_string().into();
        reply["model"] = job.model.clone().into();
        let data = serde_json::to_vec(&reply).map_err(|_| Failure::Unknown)?;
        let sealed = sealing
            .seal_artifact(job.id, data)
            .map_err(|_| Failure::Unknown)?;
        Ok(ResultData::Response { usage, sealed })
    }
    .await;
    super::artifacts::complete(jobs, job, result).await
}
