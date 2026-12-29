use inference::{Direction, Platform};
pub enum Treatment {
    Preserve,
    OmitDisplay,
    Reject,
}

pub struct FieldRule {
    pub source: Platform,
    pub direction: Direction,
    pub field: String,
    pub treatment: Treatment,
}
