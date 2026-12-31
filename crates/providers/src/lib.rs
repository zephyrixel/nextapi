//! Model adapter boundaries. No pool, billing or payment dependencies.
mod action;
pub mod adaptation;
pub mod auth;
pub mod grok;
mod profile;
pub use profile::DirectGrant;
mod antigravity;
pub mod batch;
mod bedrock;
pub mod catalog;
pub mod connector;
pub mod images;
mod inventory;
pub mod media;
mod quota;
pub use quota::Quota;
pub mod oauth;
mod oidc;
pub mod probe;
pub mod resets;
#[cfg(feature = "fixtures")]
pub use transport::simulated;
pub mod transport;
pub use auth::*;
pub use catalog::*;

pub use probe::*;
pub use transport::*;

#[cfg(test)]
mod contract;
mod safeguard;
