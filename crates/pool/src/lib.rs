//! Resource catalog, deterministic routing and advisory waiting.
pub mod catalog;
pub mod decision;
pub mod health;
pub mod routing;
pub mod wait;
pub use catalog::*;
pub use decision::*;
pub use health::*;
pub use routing::*;
pub use wait::*;
pub mod selection;
