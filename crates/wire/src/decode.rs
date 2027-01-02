pub struct DecodeBudget {
    pub total_bytes: usize,
    pub event_bytes: usize,
    pub tool_bytes: usize,
}

#[derive(Debug)]
pub enum DecodeError {
    SizeLimit,
    Malformed,
    Refused,
    ModelConflict,
    Unsupported,
    Truncated,
    EventOrder,
    InvalidTool,
}
