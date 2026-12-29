pub struct FrameState {
    pub pending: Vec<u8>,
    pub pending_cr: bool,
    pub event_name: Option<String>,
    pub data_lines: Vec<String>,
}

pub enum Signal {
    Comment,
    Data {
        event: Option<String>,
        value: String,
    },
}

impl FrameState {
    pub fn push(
        &mut self,
        _bytes: &[u8],
        _budget: &crate::DecodeBudget,
    ) -> Result<Vec<Signal>, crate::DecodeError> {
        todo!()
    }
}
