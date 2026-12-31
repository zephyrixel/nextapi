use crate::ReplyPlan;
use inference::Event;
pub struct Assembler {
    pub plan: ReplyPlan,
    pub limit_bytes: usize,
    pub events: Vec<Event>,
}
