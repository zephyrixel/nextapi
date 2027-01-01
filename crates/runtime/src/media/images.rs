use super::{Error, admission::Transport};
use application::catalog::Read as _;
use application::write::WriteMeta;
use gateway::{
    chat::Invocation,
    media::{ImageBatch, ImageSource, images},
};
use std::sync::Arc;
use storage::{PgCatalog, PgMediaJobs};
use tokio::sync::Semaphore;

#[derive(Clone)]
pub struct Submission {
    pub catalog: PgCatalog,
    pub transport: Option<Transport>,
    pub jobs: PgMediaJobs,
    pub screening: crate::moderation::Inspection,
}

impl Submission {
    pub async fn screen(
        &self,
        inv: &Invocation,
        prompt: &str,
        source: Option<&[u8]>,
    ) -> Result<(), Error> {
        crate::moderation::inspect(
            &self.screening,
            inv,
            None,
            None,
            crate::moderation::Material::Media(prompt, source),
        )
        .await
    }

    pub async fn submit(
        &self,
        meta: WriteMeta,
        inv: Invocation,
        alias: String,
        count: u8,
        input: images::Input,
    ) -> Result<i64, Error> {
        let source = if let Some(config) = &self.transport {
            let platform = self
                .catalog
                .groups(Some(inv.group))
                .await?
                .pop()
                .ok_or(Error::NotFound)?
                .platform;
            if platform == "grok" && input.source.is_some() {
                return Err(Error::Unsatisfied);
            }
            let (provider, protocol, model) = config
                .connections
                .oauth
                .iter()
                .filter(|(_, p)| p.upstream() == Some(platform.as_str()))
                .find_map(|(name, p)| {
                    ["images", "gemini_batch", "vertex_batch"]
                        .into_iter()
                        .find_map(|op| p.route(&alias, op).map(|(_, model)| (name, op, model)))
                })
                .ok_or(Error::Unsatisfied)?;
            let context = format!("image/{}/{provider}", inv.id.get());
            ImageSource::Provider {
                provider,
                protocol,
                upstream: &model.upstream,
                sealed: config.sealing.seal(context.as_bytes(), input.encode())?,
            }
        } else {
            ImageSource::Local
        };
        Ok(self
            .jobs
            .enqueue(
                meta,
                inv,
                ImageBatch {
                    alias: &alias,
                    count,
                    source,
                },
            )
            .await?)
    }
}

pub async fn clean_edit(image: Vec<u8>) -> Result<Vec<u8>, Error> {
    tokio::task::spawn_blocking(move || providers::images::clean_png(image))
        .await
        .map_err(|_| Error::Unavailable)?
        .ok_or(Error::InvalidInput)
}

const SEALED: &[u8] = b"\x00nextapi/media\x01";

pub(super) fn seal_image(
    sealing: &crate::sealing::Sealer,
    id: i64,
    image: Vec<u8>,
) -> Result<Vec<u8>, gateway::media::Failure> {
    let sealed = sealing
        .seal_artifact(id, image)
        .map_err(|_| gateway::media::Failure::Unknown)?;
    let mut output = Vec::with_capacity(SEALED.len() + sealed.len());
    output.extend_from_slice(SEALED);
    output.extend(sealed);
    Ok(output)
}

#[derive(Clone)]
pub struct Downloads {
    pub slots: Arc<Semaphore>,
    pub transport: Option<Transport>,
}

impl Downloads {
    fn open(&self, id: i64, data: Vec<u8>) -> Result<Vec<u8>, Error> {
        let Some(sealed) = data.strip_prefix(SEALED) else {
            return Ok(data);
        };
        let prefix = data.len() - sealed.len();
        let mut data = data;
        let config = self.transport.as_ref().ok_or(Error::Unavailable)?;
        Ok(config
            .sealing
            .open_artifact(id, &mut data[prefix..])?
            .to_vec())
    }
}

impl Downloads {
    pub async fn wait(
        &self,
        jobs: &PgMediaJobs,
        invocation: &Invocation,
        id: i64,
        shutdown: &tokio_util::sync::CancellationToken,
    ) -> Result<Option<Vec<u8>>, Error> {
        use gateway::media::{ImageAction, ImageState};
        use tokio::time::{Duration, Instant, sleep};
        let deadline = Instant::now() + Duration::from_secs(125);
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => return Ok(None),
                _ = sleep(Duration::from_millis(500)) => {}
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            let job = jobs.image(invocation, id, ImageAction::Read).await?;
            match job.state.parse() {
                Ok(ImageState::Queued | ImageState::Sending) => continue,
                Ok(ImageState::Completed) => {
                    let _slot = self.slots.try_acquire().map_err(|_| Error::Capacity)?;
                    let (_, output) = self.content(jobs, invocation, id).await?;
                    return Ok(Some(output));
                }
                _ => return Err(Error::Upstream),
            }
        }
    }
}

fn mime(platform: &str) -> (&'static str, &'static str) {
    if matches!(platform, "openai" | "grok" | "gemini") {
        ("image/png", "png")
    } else {
        ("image/svg+xml", "svg")
    }
}

impl Downloads {
    pub async fn content(
        &self,
        jobs: &PgMediaJobs,
        invocation: &Invocation,
        id: i64,
    ) -> Result<(&'static str, Vec<u8>), Error> {
        let task = jobs
            .image(invocation, id, gateway::media::ImageAction::Content)
            .await?;
        let data = self.open(task.call_id, task.output.ok_or(Error::NotFound)?)?;
        Ok((mime(&task.platform).0, data))
    }

    pub async fn archive(
        &self,
        jobs: &PgMediaJobs,
        invocation: &Invocation,
        id: i64,
    ) -> Result<Vec<(String, Vec<u8>)>, Error> {
        use gateway::media::{ImageAction, ImageState};
        let items = jobs.batch(invocation, id, ImageAction::Content).await?;
        if items.iter().any(|item| {
            matches!(
                item.state.parse(),
                Ok(ImageState::Queued | ImageState::Sending)
            )
        }) {
            return Err(Error::Conflict);
        }
        let mut files = Vec::new();
        for item in items {
            if let Some(output) = item.output {
                let name = format!("{}.{}", item.call_id, mime(&item.platform).1);
                files.push((name, self.open(item.call_id, output)?));
            }
        }
        if files.is_empty() {
            return Err(Error::NotFound);
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sealing::Sealer, upstream::Connections};

    #[test]
    fn historical_and_sealed_artifacts_share_download_path() {
        let sealing = Arc::new(Sealer::new(&[2; 32]).unwrap());
        let downloads = Downloads {
            slots: Arc::new(Semaphore::new(1)),
            transport: Some(Transport {
                connections: Arc::new(Connections::new(Default::default(), Default::default())),
                sealing: sealing.clone(),
            }),
        };
        let content = b"historical image bytes".to_vec();
        assert_eq!(downloads.open(41, content.clone()).unwrap(), content);
        let sealed = seal_image(&sealing, 41, content.clone()).unwrap();
        assert_eq!(downloads.open(41, sealed.clone()).unwrap(), content);
        assert!(downloads.open(42, sealed).is_err());
    }
}
