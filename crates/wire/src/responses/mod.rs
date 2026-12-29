pub enum State {
    Created,
    Output,
    Completed,
    Incomplete,
    Failed,
}

pub struct Parser {
    pub stream: crate::sse::FrameState,
    pub limits: crate::DecodeBudget,
    pub state: State,
    pub item_ids: Vec<String>,
    pub sequence: u64,
}
