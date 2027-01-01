use super::admission::Transport;
use crate::Error;
use core_types::CallId;
use gateway::{
    chat::Invocation,
    media::{Failure, ResultData, VideoQueue, admission::capability},
};
use storage::{PgMediaJobs, pg::production::Job};

pub fn output(
    sealing: &crate::sealing::Sealer,
    id: i64,
    units: u32,
    mime: &'static str,
    data: Vec<u8>,
) -> ResultData<'static> {
    match sealing.seal_artifact(id, data) {
        Ok(sealed) => ResultData::Output {
            units,
            mime,
            sealed,
        },
        Err(_) => ResultData::Unknown,
    }
}

pub async fn complete(
    jobs: &PgMediaJobs,
    job: &Job,
    outcome: Result<ResultData<'static>, Failure>,
) -> Result<(), Error> {
    let success = match &outcome {
        Ok(ResultData::Output { .. } | ResultData::Response { .. }) => true,
        Ok(_) | Err(_) => false,
    };
    jobs.finish_media(job.poll_claim()?, outcome.unwrap_or_else(Into::into))
        .await?;
    success.then_some(()).ok_or(Error::Upstream)
}

pub async fn get(
    jobs: &PgMediaJobs,
    transport: Option<&Transport>,
    invocation: &Invocation,
    id: i64,
    operation: &str,
) -> Result<(String, Vec<u8>), Error> {
    let artifact = jobs.artifact(invocation, id, true).await?;
    if capability(&artifact.operation) != operation {
        return Err(Error::NotFound);
    }
    if artifact.state != "settled" {
        return Err(Error::Conflict);
    }
    let mut sealed = artifact.sealed.ok_or(Error::NotFound)?;
    let data = transport
        .ok_or(Error::Unavailable)?
        .sealing
        .open_artifact(id, &mut sealed)?;
    Ok((artifact.mime.ok_or(Error::NotFound)?, data.to_vec()))
}

pub async fn stage(
    jobs: &PgMediaJobs,
    transport: Option<&Transport>,
    meta: application::write::WriteMeta,
    invocation: &Invocation,
    data: Vec<u8>,
) -> Result<i64, Error> {
    let sealed = transport
        .ok_or(Error::Unsatisfied)?
        .sealing
        .seal(video_context(invocation.id).as_bytes(), data)?;
    Ok(jobs.stage_video(meta, invocation, sealed).await?)
}

pub async fn staged(
    jobs: &PgMediaJobs,
    transport: Option<&Transport>,
    invocation: &Invocation,
    id: i64,
) -> Result<Vec<u8>, Error> {
    let mut data = jobs.video_file(invocation, id).await?;
    Ok(transport
        .ok_or(Error::Unsatisfied)?
        .sealing
        .open(video_context(id.try_into()?).as_bytes(), &mut data)?
        .to_vec())
}

fn video_context(id: CallId) -> String {
    format!("video/{}", id.get())
}
