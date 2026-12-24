//! Banner, modal, fullscreen and HTML messages, the formats older than scenes.
//!
//! [`DisplayContent::into_layout`] turns each of them into the scene that
//! looks the same, so one renderer serves both.

mod content;
mod convert;

pub use content::*;
