//! Model adapter boundaries. No pool, billing or payment dependencies.
pub mod auth;
pub mod catalog;
pub mod connector;
pub mod oauth;
pub mod probe;
#[cfg(feature = "fixtures")]
pub use transport::simulated;
pub mod transport;
pub use auth::*;
pub use catalog::*;

pub use probe::*;
pub use transport::*;
