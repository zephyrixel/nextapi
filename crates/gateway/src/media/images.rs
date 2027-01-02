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
    pub state: String,
    pub retain_until: chrono::DateTime<chrono::Utc>,
}

pub struct Entry {
    pub task: Task,
    pub grant_id: i64,
    pub model: String,
}

pub fn pending(state: &str) -> bool {
    matches!(
        state.parse(),
        Ok(super::ImageState::Queued | super::ImageState::Sending)
    )
}
