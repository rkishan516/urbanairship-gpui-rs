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
mod depth;
mod embedded;
mod fixtures;
mod forms;
mod grids;
mod host;
mod host_style;
mod images;
mod inference;
mod lists;
mod modal;
mod page_focus;
mod page_presses;
mod pagers;
mod presentations;
mod presses;
mod rings;
mod rows;
mod sample;
mod scrolling;
mod selection;
mod shrinking;
mod support;
mod text_fields;
mod texts;
