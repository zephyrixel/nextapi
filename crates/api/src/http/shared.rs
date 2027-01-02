//! Common console and MCP representations. Decode the same write document before
//! fingerprinting it, irrespective of the transport that supplied the revision.
pub(crate) mod adjustments;
pub(crate) mod catalog;
pub(crate) mod keys;
pub(crate) mod overview;
pub(crate) mod profile;
pub(crate) mod subscriptions;
pub(crate) mod usage;
