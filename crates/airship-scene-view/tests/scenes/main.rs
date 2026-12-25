#![allow(clippy::unwrap_used)]
// GPUI knows no element by name in a release build. See "Headless tests" in docs/gpui-notes.md.
#![cfg(debug_assertions)]

mod announcements;
mod backdrops;
mod banner;
mod boxes;
mod clock;
mod controls;
mod corners;
mod embedded;
mod fixtures;
mod forms;
mod host;
mod images;
mod lists;
mod modal;
mod pagers;
mod sample;
mod support;
mod texts;
