//! The typed layout document.
//!
//! Decoding is tolerant. Unknown fields are ignored, a field with the wrong
//! shape falls back to its default, a bad list item is dropped, and a view
//! that cannot be read becomes [`ViewKind::Unsupported`].

mod color;
mod container;
mod form;
mod graphic;
mod inference;
mod input;
mod layout;
mod outcome;
mod pager;
mod pictures;
mod presentation;
mod preset;
mod style;
mod view;
mod widget;

pub use color::*;
pub use container::*;
pub use form::*;
pub use graphic::*;
pub use inference::*;
pub use input::*;
pub use layout::*;
pub use outcome::*;
pub use pager::*;
pub use presentation::*;
pub use style::*;
pub use view::*;
pub use widget::*;
