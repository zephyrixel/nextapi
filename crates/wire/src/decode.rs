use inference::{
    Event, Input, MediaAction, Protocol, ResourceKind, SearchEngine, Terminal, Transport,
};

/// Path information that cannot be recovered from the request body.
pub enum EndpointAction {
    Generate,
    Count,
    Compact,
    Embed,
    Search(SearchEngine),
    Resource(ResourceKind, ResourceMethod),
    Media(MediaAction),
    Live,
    Realtime,
    SideChannel(core_types::SessionId),
}

pub enum ResourceMethod {
    List,
    Create,
    Read(String),
    Update(String),
    Delete(String),
    Cancel(core_types::JobId),
    Download(core_types::JobId),
}

pub struct RequestHead {
    pub protocol: Protocol,
    pub action: EndpointAction,
    pub transport: Transport,
    pub path_model: Option<String>,
    pub limits: DecodeBudget,
}

pub struct DecodeBudget {
    pub total_bytes: usize,
    pub depth: usize,
    pub event_bytes: usize,
    pub batch_events: usize,
    pub tool_bytes: usize,
}

pub enum BoundedBody {
    Document(Box<[u8]>),
    Parts(Vec<BodyPart>),
}

pub enum BodyPart {
    Field { name: String, value: String },
    Media(inference::MediaRef),
}

#[derive(Debug)]
pub enum DecodeError {
    SizeLimit,
    DepthLimit,
    Malformed,
    DuplicateField,
    ModelConflict,
    Unsupported,
    Truncated,
    EventOrder,
    InvalidTool,
}

pub fn decode(_head: RequestHead, _body: BoundedBody) -> Result<Input, DecodeError> {
    todo!()
}

pub struct Events {
    pub items: Vec<Event>,
    pub heartbeat: bool,
}

pub enum Decoder {
    Chat(crate::chat::Parser),
    Responses(crate::responses::Parser),
    Messages(crate::messages::Parser),
    Gemini(crate::gemini::Parser),
}

impl Decoder {
    pub fn new(_protocol: Protocol, _budget: DecodeBudget) -> Result<Self, DecodeError> {
        todo!()
    }

    pub fn push(&mut self, _bytes: &[u8]) -> Result<Events, DecodeError> {
        todo!()
    }

    pub fn finish(self) -> Result<Terminal, DecodeError> {
        todo!()
    }
}
