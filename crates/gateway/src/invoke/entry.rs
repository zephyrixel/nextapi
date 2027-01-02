//! Admission classes are shared by HTTP calls, socket turns and alternate grants.
use std::net::IpAddr;

pub struct Source {
    pub digest: Vec<u8>,
    pub address: IpAddr,
    pub dedicated: bool,
}

#[derive(Clone, Copy)]
pub enum Scope {
    Discovery,
    Inference,
    Count,
    Socket,
    Images,
    VideoUpload,
    VideoContent,
    VideoRead,
    VideoStatus,
    VideoSubmit,
    Seedance,
    Synthesize,
    Transcribe,
    Realtime,
    VoiceRead,
    VoiceCreate,
    VoiceUpdate,
}

impl Scope {
    pub fn budget(self) -> (&'static str, i64) {
        match self {
            Self::Discovery => ("discovery", 300),
            Self::Inference => ("inference", 3000),
            Self::Count => ("count", 60),
            Self::Socket => ("socket", 60),
            Self::Images => ("images", 120),
            Self::VideoUpload => ("video_upload", 12),
            Self::VideoContent => ("video_read", 60),
            Self::VideoRead => ("video_read", 30),
            Self::VideoStatus => ("video_status", 240),
            Self::VideoSubmit => ("videos", 30),
            Self::Seedance => ("seedance", 30),
            Self::Synthesize => ("tts", 60),
            Self::Transcribe => ("stt", 30),
            Self::Realtime => ("realtime", 10),
            Self::VoiceRead => ("voices", 60),
            Self::VoiceCreate => ("voices", 12),
            Self::VoiceUpdate => ("voices", 30),
        }
    }
}
