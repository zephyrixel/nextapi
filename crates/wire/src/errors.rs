use crate::Frames;
use inference::{Fault, Protocol};
pub enum Phase {
    BeforeHeaders,
    HeadersWritten,
    Streaming,
    Closed,
}

pub enum ErrorReply {
    Response { status: u16, body: Box<[u8]> },
    Stream(Frames),
    Close,
}

pub fn render_error(_protocol: Protocol, _phase: Phase, _fault: Fault) -> ErrorReply {
    todo!()
}
