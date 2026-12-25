//! Web pages and videos inside a GPUI window.

mod allow_list;
pub mod bridge;
mod close_button;
mod content;
pub mod guest;
#[cfg(target_os = "windows")]
mod host;
#[doc(hidden)]
pub mod mouse;
#[cfg(not(target_os = "windows"))]
mod no_host;
pub mod outline;
pub mod page;
pub mod player;
mod script;
pub mod shade;

pub use allow_list::{InvalidPattern, Scope, UrlAllowList};
pub use close_button::{CloseButton, close_button};
pub use content::WebContent;
