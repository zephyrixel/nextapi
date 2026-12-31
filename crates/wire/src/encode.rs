use inference::{Protocol, Transport};

pub struct Payload {
    pub operation: inference::OperationKind,
    pub transport: Transport,
    pub body: crate::BoundedBody,
}

pub struct ReplyPlan {
    pub protocol: Protocol,
    pub display_model: String,
    pub transport: Transport,
    pub end: EndStyle,
}

pub enum EndStyle {
    Document,
    Sentinel,
    TerminalEvent,
    Close,
}

pub struct Frames {
    pub chunks: Vec<Box<[u8]>>,
    pub terminal: bool,
}

pub enum EncodeError {
    Unsupported,
    Limit,
    InvalidEvent,
    InvalidExtension,
    AlreadyEnded,
}
