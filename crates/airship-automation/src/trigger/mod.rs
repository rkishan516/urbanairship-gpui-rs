//! What makes a schedule run, or gives up on one that is waiting.

mod definition;
mod event;
mod matching;
#[cfg(test)]
mod tests;
mod url_pattern;

pub(crate) use definition::Role;
pub use definition::Trigger;
pub use event::{SessionState, TriggerEvent};
pub(crate) use event::{events_for, url_event};
pub use matching::Progress;
