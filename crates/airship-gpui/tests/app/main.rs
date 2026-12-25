//! An app and its user, against a server on this computer.
// GPUI knows no element by name in a release build. See "Headless tests" in docs/gpui-notes.md.
#![cfg(debug_assertions)]
#![allow(clippy::unwrap_used)]

mod embedded;
mod forms;
mod hosted;
mod inference;
mod lifecycle;
mod messages;
mod notifications;
mod pictures;
mod places;
mod preferences;
mod push;
mod quick_start;
mod registrations;
mod support;
mod windows;
