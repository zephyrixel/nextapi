//! Operation semantics, independent of transport and pricing. In particular,
//! a voice session and an audio turn are different billable operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallOperation {
    Generate,
    Image,
    Cache,
    Search,
    Synthesize,
    Transcribe,
    AudioTurn,
    VoiceSession,
    VideoDuration,
    Video480,
    Video720,
    Video1080,
    VideoTokens,
    VideoRead,
}

impl CallOperation {
    /// Names shared by model discovery, preview and online calls. Media
    /// submissions with additional parameters select a typed operation.
    pub const NAMED: &'static [(&'static str, Self)] = &[
        ("chat", Self::Generate),
        ("responses", Self::Generate),
        ("messages", Self::Generate),
        ("generateContent", Self::Generate),
        ("embeddings", Self::Generate),
        ("interactions", Self::Generate),
        ("systemone", Self::Generate),
        ("live", Self::Generate),
        ("images", Self::Image),
        ("cachedContents", Self::Cache),
        ("web_search", Self::Search),
        ("alpha_search", Self::Search),
        ("x_search", Self::Search),
        ("proxy_search", Self::Search),
        ("tts", Self::Synthesize),
        ("stt", Self::Transcribe),
        ("realtime", Self::AudioTurn),
        ("video", Self::VideoDuration),
    ];

    pub fn named(name: &str) -> Option<Self> {
        Self::NAMED
            .iter()
            .find_map(|&(n, op)| (n == name).then_some(op))
    }

    pub fn video(height: u16) -> Option<Self> {
        match height {
            480 => Some(Self::Video480),
            720 => Some(Self::Video720),
            1080 => Some(Self::Video1080),
            _ => None,
        }
    }

    pub fn limit(self, context: u32) -> u32 {
        match self {
            Self::Image | Self::Search => 1,
            Self::Cache => u32::MAX,
            Self::Synthesize => 10_000,
            Self::Transcribe => 600_000,
            Self::AudioTurn => 120_000,
            Self::VideoDuration => 15_000,
            _ => context,
        }
    }
}

/// Provider or decoder facts before rounding to the quoted unit.
#[derive(Clone, Copy, Debug)]
pub enum MediaMeasurement {
    Characters(u32),
    Elapsed { ticks: u64, ticks_per_second: u64 },
}
