use crate::{EncodeError, Frames, ReplyPlan};
use inference::{Event, Terminal};
pub struct Assembler {
    pub plan: ReplyPlan,
    pub limit_bytes: usize,
    pub events: Vec<Event>,
}

impl Assembler {
    pub fn push(&mut self, _event: Event) -> Result<(), EncodeError> {
        todo!()
    }

    pub fn finish(self, _terminal: Terminal) -> Result<Frames, EncodeError> {
        todo!()
    }
}
