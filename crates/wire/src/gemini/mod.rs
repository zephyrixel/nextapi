mod live;
pub use live::LiveSession;

pub struct Candidate {
    pub index: u32,
    pub parts: Vec<inference::Part>,
    pub reason: Option<inference::StopReason>,
}

pub struct Parser {
    pub stream: crate::sse::FrameState,
    pub limits: crate::DecodeBudget,
    pub candidates: Vec<Candidate>,
}
