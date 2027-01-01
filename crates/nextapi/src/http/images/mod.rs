//! Both HTTP surfaces share request validation, admission and output handling.
pub(super) mod api;
pub mod console;
use crate::http::{common::*, dto::ErrorCode};
pub use ::api::http::media::images::Generation;
use gateway::{chat::Invocation, media::images};
use runtime::media::images::Downloads;
pub(crate) use runtime::media::images::Submission as BatchSubmission;

pub(crate) const MAX_IMAGES: u8 = gateway::MediaJobs::MAX_IMAGES;
pub(crate) const MAX_PROMPT_BYTES: usize = images::MAX_PROMPT_BYTES;

async fn submit(
    submission: &BatchSubmission,
    headers: &HeaderMap,
    inv: Invocation,
    body: Generation,
) -> Result<i64> {
    let count = body.n.unwrap_or(1);
    if !images::valid_request(&body.prompt, count, body.size.as_deref()) {
        return Err(ErrorCode::InvalidInput);
    }
    submission
        .screen(&inv, &body.prompt, body.source.as_deref())
        .await?;
    let meta = ::api::http::write::metadata(
        headers,
        None,
        &(inv.grant.get(), &body, body.source.as_ref().map(digest)),
    )?;
    let alias = text(body.model)?;
    Ok(submission
        .submit(
            meta,
            inv,
            alias,
            count,
            images::Input {
                prompt: body.prompt,
                source: body.source,
            },
        )
        .await?)
}

async fn download(
    downloads: &Downloads,
    jobs: &storage::PgMediaJobs,
    inv: &Invocation,
    id: i64,
    batch: bool,
) -> Result<Response> {
    let _slot = downloads
        .slots
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let (mime, bytes) = if batch {
        let files = downloads.archive(jobs, inv, id).await?;
        (
            "application/zip",
            ::api::http::media::images::zip(files).await?,
        )
    } else {
        downloads.content(jobs, inv, id).await?
    };
    Ok(::api::http::media::images::download(mime, bytes))
}
