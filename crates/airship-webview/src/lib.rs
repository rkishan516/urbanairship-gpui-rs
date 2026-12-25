//! Web pages and videos inside a GPUI window.

mod allow_list;
pub mod bridge;
pub mod page;
pub mod player;
mod script;

pub use allow_list::{InvalidPattern, Scope, UrlAllowList};
