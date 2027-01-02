use crate::{Error, sealing::Sealer, upstream::Transport};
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
    pub downloads: Downloads,
    pub shutdown: tokio_util::sync::CancellationToken,
}

impl application::images::Generate for Submission {
    fn configured(&self) -> bool {
        self.transport.is_some()
    }
    async fn wait(&self, inv: &Invocation, batch: i64) -> Result<Option<Vec<u8>>, Error> {
        self.downloads.wait(inv, batch, &self.shutdown).await
    }

    async fn screen(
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

    async fn submit(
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
                .ok_or(Error::Missing)?
                .platform;
            if !images::accepts_source(&platform, input.source.is_some()) {
                return Err(Error::Denied);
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
                .ok_or(Error::Denied)?;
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
    async fn clean_edit(&self, image: Vec<u8>) -> Result<Vec<u8>, Error> {
        tokio::task::spawn_blocking(move || providers::images::clean_png(image))
            .await
            .map_err(|_| Error::Unavailable)?
            .ok_or(Error::Invalid)
    }
}

const SEALED: &[u8] = b"\x00nextapi/media\x01";

pub(super) fn seal_image(
    sealing: &Sealer,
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
    pub jobs: PgMediaJobs,
    pub slots: Arc<Semaphore>,
    pub sealing: Option<Arc<Sealer>>,
}

fn open_image(sealing: Option<&Sealer>, id: i64, mut data: Vec<u8>) -> Result<Vec<u8>, Error> {
    let Some(sealed) = data.strip_prefix(SEALED) else {
        return Ok(data);
    };
    let prefix = data.len() - sealed.len();
    let sealing = sealing.ok_or(Error::Unavailable)?;
    Ok(sealing.open_artifact(id, &mut data[prefix..])?.to_vec())
}

impl Downloads {
    async fn wait(
        &self,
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
            let job = self.jobs.image(invocation, id, ImageAction::Read).await?;
            match job.state.parse() {
                Ok(ImageState::Queued | ImageState::Sending) => continue,
                Ok(ImageState::Completed) => {
                    let _slot = self.slots.try_acquire().map_err(|_| Error::Capacity)?;
                    let (_, output) =
                        application::images::Download::content(self, invocation, id).await?;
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

impl application::images::Download for Downloads {
    async fn content(
        &self,
        invocation: &Invocation,
        id: i64,
    ) -> Result<(&'static str, Vec<u8>), Error> {
        let task = self
            .jobs
            .image(invocation, id, gateway::media::ImageAction::Content)
            .await?;
        let data = open_image(
            self.sealing.as_deref(),
            task.call_id,
            task.output.ok_or(Error::Missing)?,
        )?;
        Ok((mime(&task.platform).0, data))
    }

    async fn archive(
        &self,
        invocation: &Invocation,
        id: i64,
    ) -> Result<Vec<(String, Vec<u8>)>, Error> {
        use gateway::media::ImageAction;
        let items = self
            .jobs
            .batch(invocation, id, ImageAction::Content)
            .await?;
        if items.iter().any(|item| images::pending(&item.state)) {
            return Err(Error::Conflict);
        }
        let mut files = Vec::new();
        for item in items {
            if let Some(output) = item.output {
                let name = format!("{}.{}", item.call_id, mime(&item.platform).1);
                files.push((
                    name,
                    open_image(self.sealing.as_deref(), item.call_id, output)?,
                ));
            }
        }
        if files.is_empty() {
            return Err(Error::Missing);
        }
        Ok(files)
    }
}

pub async fn authorize(
    jobs: PgMediaJobs,
    waiting: Arc<storage::RedisWaitRoom>,
    user: i64,
    grant: i64,
    ip: std::net::IpAddr,
) -> Result<Invocation, Error> {
    let inv = jobs.owned_grant(user, grant, ip).await?;
    let (category, limit) = gateway::invoke::entry::Scope::Images.budget();
    waiting
        .throttle_subject(category, inv.grant.get(), limit)
        .await?;
    Ok(inv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_and_sealed_artifacts_share_download_path() {
        let sealing = Sealer::new(&[2; 32]).unwrap();
        let content = b"historical image bytes".to_vec();
        assert_eq!(open_image(None, 41, content.clone()).unwrap(), content);
        let sealed = seal_image(&sealing, 41, content.clone()).unwrap();
        assert_eq!(
            open_image(Some(&sealing), 41, sealed.clone()).unwrap(),
            content
        );
        assert!(open_image(Some(&sealing), 42, sealed).is_err());
    }
}
