use crate::Frames;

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
