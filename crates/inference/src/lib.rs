//! Provider-independent inference semantics.
pub mod intent;
pub mod operation;
mod target;

pub use operation::{CallOperation, MediaMeasurement};
pub use target::Platform;
pub mod chat;

pub mod failure;

pub mod media;
