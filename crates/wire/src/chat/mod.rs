pub struct Choice {
    pub index: u32,
    pub tool_indices: Vec<u32>,
    pub reason: Option<inference::StopReason>,
}

pub struct Parser {
    pub stream: crate::sse::FrameState,
    pub limits: crate::DecodeBudget,
    pub choices: Vec<Choice>,
    pub done: bool,
}

mod bridge;
pub use bridge::{CountRequest, Format, MessagesRequest, ResponsesRequest};
mod calls;
pub(crate) use calls::Calls;
mod reply;
pub use reply::LIMITS;
pub use reply::{Part, ResponseDecoder};
