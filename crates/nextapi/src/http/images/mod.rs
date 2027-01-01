//! Both HTTP surfaces share request validation, admission and output handling.
pub(super) mod api;
pub mod console;
use crate::http::{common::*, dto::ErrorCode};
use gateway::{
    MediaJobs,
    media::{ImageBatch, ImageSource},
};
use gateway::{chat::Invocation, media::ImageAction};
use serde::{Deserialize, Serialize};
use storage::pg::jobs::Image;
use utoipa::ToSchema;

#[derive(Clone)]
pub(crate) struct BatchSubmission {
    pub(crate) catalog: storage::PgCatalog,
    pub(crate) integrations: crate::integrations::Configured,
    pub(crate) media_jobs: storage::PgMediaJobs,
    pub(crate) screening: crate::moderation::Inspection,
}
#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Generation {
    model: String,
    prompt: String,
    n: Option<u8>,
    size: Option<String>,
    #[serde(skip)]
    source: Option<Vec<u8>>,
}

pub(crate) const MAX_IMAGES: u8 = MediaJobs::MAX_IMAGES;
pub(crate) const MAX_PROMPT_BYTES: usize = 4096;

async fn submit(
    submission: &BatchSubmission,
    headers: &HeaderMap,
    inv: Invocation,
    body: Generation,
) -> Result<i64> {
    let count = body.n.unwrap_or(1);
    if !(1..=MAX_IMAGES).contains(&count)
        || body.prompt.trim().is_empty()
        || body.prompt.len() > MAX_PROMPT_BYTES
        || body.prompt.chars().any(char::is_control)
        || body.size.as_deref().is_some_and(|s| s != "1024x1024")
    {
        return Err(ErrorCode::InvalidInput);
    }
    super::moderation::inspect(
        &submission.screening,
        &inv,
        None,
        None,
        super::moderation::Material::Media(&body.prompt, body.source.as_deref()),
    )
    .await?;
    let meta = ::api::http::write::metadata(
        headers,
        None,
        &(inv.grant.get(), &body, body.source.as_ref().map(digest)),
    )?;
    let alias = text(body.model)?;
    let Some(config) = submission.integrations.as_ref() else {
        return Ok(submission
            .media_jobs
            .enqueue(
                meta,
                inv,
                ImageBatch {
                    alias: &alias,
                    count,
                    source: ImageSource::Local,
                },
            )
            .await?);
    };
    let platform = submission
        .catalog
        .groups(Some(inv.group))
        .await?
        .pop()
        .ok_or(ErrorCode::NotFound)?
        .platform;
    if platform == "grok" && body.source.is_some() {
        return Err(ErrorCode::Unsatisfied);
    }
    let (provider, protocol, model) = config
        .connections
        .oauth
        .iter()
        .filter(|(_, p)| p.upstream() == Some(platform.as_str()))
        .find_map(|(name, p)| {
            ["images", "gemini_batch", "vertex_batch"]
                .into_iter()
                .find_map(|op| p.route(&alias, op).map(|(_, m)| (name, op, m)))
        })
        .ok_or(ErrorCode::Unsatisfied)?;
    let batch = inv.id.get();
    let sealed = config
        .sealing
        .seal(format!("image/{batch}/{provider}").as_bytes(), {
            // The prompt cannot contain NUL. Retain the existing text-only encoding.
            let mut input = body.prompt.into_bytes();
            if let Some(image) = body.source {
                input.push(0);
                input.extend(image);
            }
            input
        })?;
    Ok(submission
        .media_jobs
        .enqueue(
            meta,
            inv,
            ImageBatch {
                alias: &alias,
                count,
                source: ImageSource::Provider {
                    provider,
                    protocol,
                    upstream: &model.upstream,
                    sealed,
                },
            },
        )
        .await?)
}

async fn download(
    downloads: &crate::composition::Downloads,
    jobs: &storage::PgMediaJobs,
    inv: &Invocation,
    id: i64,
    batch: bool,
) -> Result<Response> {
    let _slot = downloads.0.try_acquire().map_err(|_| ErrorCode::Capacity)?;
    let (mime, bytes) = if batch {
        let items = jobs.batch(inv, id, ImageAction::Content).await?;
        if items
            .iter()
            .any(|i| matches!(i.state.as_str(), "queued" | "sending"))
        {
            return Err(ErrorCode::Conflict);
        }
        if items.iter().all(|i| i.output.is_none()) {
            return Err(ErrorCode::NotFound);
        }
        let bytes = tokio::task::spawn_blocking(move || zip_batch(items))
            .await
            .map_err(|_| ErrorCode::Unavailable)?
            .map_err(|_| ErrorCode::Unavailable)?;
        ("application/zip", bytes)
    } else {
        let task = jobs.image(inv, id, ImageAction::Content).await?;
        let mime = if matches!(task.platform.as_str(), "openai" | "grok" | "gemini") {
            "image/png"
        } else {
            "image/svg+xml"
        };
        (mime, task.output.ok_or(ErrorCode::NotFound)?)
    };
    Ok((
        [
            ("content-type", mime),
            ("content-disposition", "attachment"),
            ("content-security-policy", "default-src 'none'; sandbox"),
        ],
        bytes,
    )
        .into_response())
}

fn zip_batch(items: Vec<Image>) -> zip::result::ZipResult<Vec<u8>> {
    use std::io::{Cursor, Write};
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for item in items {
        if let Some(bytes) = item.output {
            let extension = if matches!(item.platform.as_str(), "openai" | "grok" | "gemini") {
                "png"
            } else {
                "svg"
            };
            output.start_file(format!("{}.{}", item.call_id, extension), options)?;
            output.write_all(&bytes)?;
        }
    }
    Ok(output.finish()?.into_inner())
}
