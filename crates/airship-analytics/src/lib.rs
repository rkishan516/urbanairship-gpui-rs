//! Custom events, screen tracking, associated identifiers, sessions and usage reports.
//!
//! [`Analytics`] is the entry point. It also implements
//! [`EventSink`](airship_core::seams::EventSink), which is how sibling crates report.
//! The wire format is described in `docs/protocol/analytics.md`.

mod analytics;
mod custom_event;
mod delivery;
mod event;
mod identifiers;
mod outbox;
mod push;
mod screen;
mod session;
pub mod templates;

pub use analytics::{Analytics, Tracked};
pub use custom_event::CustomEvent;
pub use identifiers::{AssociatedIdentifiers, AssociatedIdentifiersEditor};
