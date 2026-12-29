pub enum State {
    MessageStart,
    Block(u32),
    BlockEnd(u32),
    MessageDelta,
    MessageEnd,
}

pub struct Parser {
    pub stream: crate::sse::FrameState,
    pub limits: crate::DecodeBudget,
    pub state: State,
    pub open_blocks: Vec<u32>,
}
