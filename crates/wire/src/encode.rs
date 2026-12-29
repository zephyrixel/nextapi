use inference::{Event, Prepared, Protocol, Target, Transport};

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

pub fn encode_request(_target: &Target, _input: &Prepared) -> Result<Payload, EncodeError> {
    todo!()
}

pub fn encode(_plan: &ReplyPlan, _event: &Event) -> Result<Frames, EncodeError> {
    todo!()
}
