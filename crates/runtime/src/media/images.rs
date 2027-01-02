use crate::{Error, sealing::Sealer, upstream::Transport};
use application::catalog::Read as _;
use application::images::Jobs as _;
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
            let (provider, protocol, model) =
                providers::models::Directory::new(&config.connections.oauth)
                    .image(&platform, &alias)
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
        use gateway::media::{Delivery, ImageAction};
        use tokio::time::{Duration, Instant, sleep};
        let deadline = Instant::now() + images::SYNC_TIMEOUT;
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => return Ok(None),
                _ = sleep(Duration::from_millis(500)) => {}
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            let task = self.jobs.task(invocation, id, ImageAction::Read).await?;
            match task.state.delivery() {
                Delivery::Wait => continue,
                Delivery::Accepted => return Ok(None),
                Delivery::Content => {
                    let _slot = self.slots.try_acquire().map_err(|_| Error::Capacity)?;
                    let (_, output) =
                        application::images::Download::content(self, invocation, id).await?;
                    return Ok(Some(output));
                }
                Delivery::Failed => return Err(Error::Upstream),
            }
        }
    }
}

impl application::images::Download for Downloads {
    async fn content(
        &self,
        invocation: &Invocation,
        id: i64,
    ) -> Result<(&'static str, Vec<u8>), Error> {
        let image = self
            .jobs
            .image(invocation, id, gateway::media::ImageAction::Content)
            .await?;
        let mime = image.format().0;
        let data = open_image(
            self.sealing.as_deref(),
            image.task.call_id,
            image.output.ok_or(Error::Missing)?,
        )?;
        Ok((mime, data))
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
        images::archive(items)
            .map_err(super::download_error)?
            .into_iter()
            .map(|(id, name, bytes)| Ok((name, open_image(self.sealing.as_deref(), id, bytes)?)))
            .collect()
    }
}

pub async fn authorize(
    jobs: PgMediaJobs,
    waiting: Arc<storage::RedisWaitRoom>,
    user: i64,
    grant: i64,
    ip: std::net::IpAddr,
) -> Result<Invocation, Error> {
    let inv = jobs.owner(user, grant, ip).await?;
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
