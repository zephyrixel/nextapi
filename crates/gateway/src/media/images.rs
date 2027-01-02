use super::{Delivery, DownloadError, ImageState};

pub const SYNC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(125);
pub const MAX_PROMPT_BYTES: usize = 4096;

pub fn valid_request(prompt: &str, count: u8, size: Option<&str>) -> bool {
    (1..=super::MediaJobs::MAX_IMAGES).contains(&count)
        && !prompt.trim().is_empty()
        && prompt.len() <= MAX_PROMPT_BYTES
        && !prompt.chars().any(char::is_control)
        && size.is_none_or(|size| size == "1024x1024")
}

pub struct Input {
    pub prompt: String,
    pub source: Option<Vec<u8>>,
}

impl Input {
    pub fn encode(self) -> Vec<u8> {
        let mut bytes = self.prompt.into_bytes();
        if let Some(source) = self.source {
            bytes.push(0);
            bytes.extend(source);
        }
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Option<(&str, Option<Vec<u8>>)> {
        let (prompt, source) = match bytes.iter().position(|&b| b == 0) {
            Some(end) => (&bytes[..end], Some(bytes[end + 1..].to_vec())),
            None => (bytes, None),
        };
        Some((std::str::from_utf8(prompt).ok()?, source))
    }
}

pub fn synchronous(count: u8, configured: bool) -> bool {
    count == 1 && configured
}
pub fn accepts_source(platform: &str, has_source: bool) -> bool {
    platform != "grok" || !has_source
}

pub struct Task {
    pub call_id: i64,
    pub batch_id: i64,
    pub state: ImageState,
    pub retain_until: chrono::DateTime<chrono::Utc>,
}

pub struct Entry {
    pub task: Task,
    pub grant_id: i64,
    pub model: String,
}

/// Content is only selected on a download. Listing a task never fetches it.
pub struct Image {
    pub task: Task,
    pub platform: String,
    pub output: Option<Vec<u8>>,
}

impl ImageState {
    /// A reviewer can confirm usage, but cannot supply a missing artifact.
    pub fn after_review(meter: ledger::MeterSpec) -> Option<Self> {
        (meter == ledger::MeterSpec::IMAGES).then_some(Self::Failed)
    }

    pub fn delivery(self) -> Delivery {
        match self {
            Self::Queued | Self::Sending => Delivery::Wait,
            Self::Completed => Delivery::Content,
            Self::Cancelled | Self::Deleted | Self::Failed | Self::Review => Delivery::Failed,
        }
    }
}

impl Image {
    pub fn format(&self) -> (&'static str, &'static str) {
        match self.platform.as_str() {
            "openai" | "grok" | "gemini" => ("image/png", "png"),
            _ => ("image/svg+xml", "svg"),
        }
    }
}

/// Partial successes are downloadable together once all jobs have stopped.
pub fn archive(images: Vec<Image>) -> Result<Vec<(i64, String, Vec<u8>)>, DownloadError> {
    let mut files = Vec::new();
    for image in images {
        if image.task.state.delivery() == Delivery::Wait {
            return Err(DownloadError::Pending);
        }
        let id = image.task.call_id;
        let extension = image.format().1;
        if let Some(data) = image.output {
            files.push((id, format!("{id}.{extension}"), data));
        }
    }
    if files.is_empty() {
        return Err(DownloadError::Missing);
    }
    Ok(files)
}

/// Historical local image payload. It has no upstream submission.
pub(super) const LOCAL_OUTPUT: &[u8]=br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><rect width="64" height="64" fill="#172554"/><circle cx="32" cy="32" r="19" fill="#5eead4"/></svg>"##;
