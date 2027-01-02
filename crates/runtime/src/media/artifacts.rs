use crate::Error;
use crate::upstream::Transport;
use core_types::CallId;
use gateway::media::jobs::Job;
use gateway::{
    chat::Invocation,
    media::{Failure, ResultData, VideoQueue},
};
use storage::PgMediaJobs;

pub(super) fn output(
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

pub(super) async fn complete(
    jobs: &PgMediaJobs,
    job: &Job,
    outcome: Result<ResultData<'static>, Failure>,
) -> Result<(), Error> {
    let result = outcome.unwrap_or_else(Into::into);
    let success = result.has_output();
    jobs.finish_media(job.claim, result).await?;
    success.then_some(()).ok_or(Error::Upstream)
}

pub(super) async fn get(
    jobs: &PgMediaJobs,
    transport: Option<&Transport>,
    invocation: &Invocation,
    id: i64,
    operation: &str,
) -> Result<(String, Vec<u8>), Error> {
    let artifact = jobs.artifact(invocation, id, true).await?;
    let (mime, mut sealed) = artifact
        .into_content(operation)
        .map_err(super::download_error)?;
    let data = transport
        .ok_or(Error::Unavailable)?
        .sealing
        .open_artifact(id, &mut sealed)?;
    Ok((mime, data.to_vec()))
}

async fn stage(
    jobs: &PgMediaJobs,
    transport: Option<&Transport>,
    meta: application::write::WriteMeta,
    invocation: &Invocation,
    data: Vec<u8>,
) -> Result<i64, Error> {
    let sealed = transport
        .ok_or(Error::Denied)?
        .sealing
        .seal(video_context(invocation.id).as_bytes(), data)?;
    Ok(jobs.stage_video(meta, invocation, sealed).await?)
}

pub(super) async fn staged(
    jobs: &PgMediaJobs,
    transport: Option<&Transport>,
    invocation: &Invocation,
    id: i64,
) -> Result<Vec<u8>, Error> {
    let mut data = jobs.video_file(invocation, id).await?;
    Ok(transport
        .ok_or(Error::Denied)?
        .sealing
        .open(video_context(id.try_into()?).as_bytes(), &mut data)?
        .to_vec())
}

fn video_context(id: CallId) -> String {
    format!("video/{}", id.get())
}

#[derive(Clone)]
pub struct Files {
    pub jobs: PgMediaJobs,
    pub transport: Option<Transport>,
}
impl application::video::Files for Files {
    async fn upload(
        &self,
        i: &Invocation,
        meta: application::write::WriteMeta,
        bytes: Vec<u8>,
    ) -> Result<i64, Error> {
        if !gateway::media::video::acceptable_upload(
            bytes.len(),
            providers::media::video_duration(&bytes),
        ) {
            return Err(Error::Invalid);
        }
        stage(&self.jobs, self.transport.as_ref(), meta, i, bytes).await
    }
    async fn delete(&self, i: &Invocation, id: i64) -> Result<(), Error> {
        Ok(self.jobs.delete_video(i, id).await?)
    }
    async fn file(&self, i: &Invocation, id: i64) -> Result<Vec<u8>, Error> {
        staged(&self.jobs, self.transport.as_ref(), i, id).await
    }
    async fn get(
        &self,
        i: &Invocation,
        id: i64,
        operation: &str,
    ) -> Result<(String, Vec<u8>), Error> {
        get(&self.jobs, self.transport.as_ref(), i, id, operation).await
    }
}
