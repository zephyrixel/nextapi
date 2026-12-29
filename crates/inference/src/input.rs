use crate::{Extension, MediaRef, Message, Part};
use core_types::{JobId, SessionId};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protocol {
    Chat,
    Responses,
    Messages,
    Gemini,
    SystemOne,
    Media,
    Realtime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transport {
    Http,
    Sse,
    WebSocket,
    EventStream,
    Multipart,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperationKind {
    Generate,
    Count,
    Embed,
    Search,
    Resource,
    Media,
    Realtime,
}

// Attempts share the original body, including ordered parts and extensions.
#[derive(Clone)]
pub struct Input {
    pub protocol: Protocol,
    pub public_model: String,
    pub operation: Arc<Operation>,
    pub transport: Transport,
    pub extensions: Arc<[Extension]>,
}

pub enum Operation {
    Generate(Generation),
    Count {
        messages: Vec<Message>,
        precision: CountPrecision,
    },
    Embed {
        inputs: Vec<Vec<Part>>,
        dimensions: Option<u32>,
    },
    Search {
        engine: SearchEngine,
        query: String,
        limit: u32,
    },
    Resource {
        kind: ResourceKind,
        action: ResourceAction,
    },
    Media(MediaSubmission),
    Realtime {
        session: SessionId,
        turn: u64,
        content: Vec<Part>,
    },
}

pub struct Generation {
    pub messages: Vec<Message>,
    pub max_output: Option<u64>,
    pub choices: u32,
    pub tools: Vec<ToolSpec>,
    pub output_schema: Option<Box<[u8]>>,
    pub continuation: Option<String>,
    pub cache_seconds: Option<u64>,
}

pub struct ToolSpec {
    pub namespace: Option<String>,
    pub name: String,
    pub schema: Box<[u8]>,
}

pub enum CountPrecision {
    Exact,
    Estimate,
}

pub enum SearchEngine {
    Alpha,
    Web,
    Social,
}

pub enum ResourceKind {
    Model,
    Cache,
    File,
    Job,
    Voice,
    Response,
    Interaction,
    LiveSession,
}

pub enum ResourceAction {
    List,
    Create(Vec<Part>),
    Read(String),
    Update(String, Vec<Part>),
    Delete(String),
    Cancel(JobId),
    Download(JobId),
    Compact(Vec<Message>),
    Attach(SessionId),
}

pub struct MediaSubmission {
    pub action: MediaAction,
    pub content: Vec<Part>,
    pub sources: Vec<MediaRef>,
    pub mode: SubmissionMode,
}

pub enum MediaAction {
    Image,
    EditImage,
    Video,
    EditVideo,
    ExtendVideo,
    Speech,
    Transcribe,
}

pub enum SubmissionMode {
    Synchronous,
    Deferred,
    Batch { items: u32 },
}
