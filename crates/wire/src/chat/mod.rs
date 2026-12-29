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
