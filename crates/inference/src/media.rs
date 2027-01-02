pub struct ResponseUsage {
    pub input: u32,
    pub output: u32,
    pub total: u32,
    pub cached: Option<u32>,
}

pub const VIDEO_LIMIT: usize = 32 * 1024 * 1024;
pub const AUDIO_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoProtocol {
    Seedance,
    Grok,
    Standard,
}

pub enum VideoInput {
    Seedance {
        ratio: String,
        generate_audio: bool,
        watermark: bool,
    },
    Grok,
    Standard {
        aspect_ratio: Option<String>,
        edit: bool,
    },
}
