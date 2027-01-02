//! Bounded conversions only. All transport and scheduling belong to callers.
pub mod adaptation;
pub mod chat;
mod decode;
pub mod gemini;
pub mod messages;
pub mod native;
pub mod profiles;
pub mod responses;
pub mod search;
pub mod sse;

pub use decode::{DecodeBudget, DecodeError};

pub mod history;

pub mod media;
