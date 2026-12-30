//! Bounded conversions only. All transport and scheduling belong to callers.
pub mod adaptation;
pub mod assemble;
pub mod chat;
pub mod decode;
pub mod encode;
pub mod errors;
pub mod extensions;
pub mod gemini;
pub mod messages;
pub mod native;
pub mod responses;
pub mod search;
pub mod sse;

pub use decode::*;
pub use encode::*;
pub use errors::*;
