#![allow(clippy::unwrap_used)]
// GPUI knows no element by name in a release build. See "Headless tests" in docs/gpui-notes.md.
#![cfg(debug_assertions)]

mod banner;
mod clock;
mod controls;
mod embedded;
mod fixtures;
mod forms;
mod grids;
mod host;
mod inference;
mod modal;
mod pagers;
mod sample;
mod support;
