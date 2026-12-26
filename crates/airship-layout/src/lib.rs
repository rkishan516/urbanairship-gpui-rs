//! Airship Scenes and in-app messages, with no rendering.

mod lossy;
mod name;
mod opening;
mod shuffle;
mod version;

pub mod environment;
pub mod legacy;
pub mod markdown;
pub mod model;
pub mod predicate;
pub mod report;
pub mod scene;

pub use version::{Bound, VersionMatcher};
