//! Model adapter boundaries. No pool, billing or payment dependencies.
pub mod auth;
pub mod catalog;
pub mod connector;
pub mod oauth;
pub mod probe;
pub mod simulated;
pub mod transport;
pub use auth::*;
pub use catalog::*;
pub use connector::*;
pub use probe::*;
pub use transport::*;
