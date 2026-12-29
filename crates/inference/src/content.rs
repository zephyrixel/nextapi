use crate::{Platform, Protocol};

pub enum Role {
    System,
    Developer,
    User,
    Assistant,
    Tool,
}

pub struct Message {
    pub role: Role,
    pub parts: Vec<Part>,
}

pub struct ToolCallId(pub String);
pub struct ToolCall {
    pub id: ToolCallId,
    pub namespace: Option<String>,
    pub name: String,
    pub arguments: Box<[u8]>,
}

pub struct ToolResult {
    pub call: ToolCallId,
    pub output: Vec<Part>,
    pub failed: bool,
}

pub struct MediaRef {
    pub object: String,
    pub kind: MediaKind,
    pub length: u64,
}

pub enum MediaKind {
    Image,
    Video,
    Audio,
    Document,
}

pub struct Extension {
    pub source: Platform,
    pub protocol: Protocol,
    pub name: String,
    pub value: Box<[u8]>,
    pub required: bool,
}

pub enum Part {
    Text(String),
    Media(MediaRef),
    ToolCall(ToolCall),
    ToolResult(ToolResult),
    SourceMetadata(Extension),
}
