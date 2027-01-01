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
