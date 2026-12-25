//! Uses the form, the modal and the prompt the way a person would, in GPUI's headless windows.
// GPUI knows no element by name in a release build. See "Headless tests" in docs/gpui-notes.md.
#![cfg(debug_assertions)]

mod form;
mod modal;
mod own_view;
mod prompt;
mod support;
mod theme;
