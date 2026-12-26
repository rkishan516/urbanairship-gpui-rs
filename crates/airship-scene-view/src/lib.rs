//! GPUI renderer for Airship scenes and in-app messages.
//!
//! [`SceneView`] draws one `AirshipLayout`. The rules of the scene (paging,
//! forms, visibility, branching) live in `airship_layout::scene::SceneState`.
//! This crate turns clicks, keys and time into its events, and hands its
//! effects to the host as [`SceneViewEvent`]s and [`SceneServices`] calls.
//!
//! ```ignore
//! airship_scene_view::init(cx);
//! can_display_in(&layout, &options.environment, &options.seed, &*services)?;
//! let scene = cx.new(|cx| SceneView::new(layout, options, services, window, cx));
//! cx.subscribe(&scene, |this, _, event: &SceneViewEvent, cx| { /* report, run, drop */ });
//! div().child(content).child(scene)
//! ```
//!
//! The host renders the view as an ordinary child. A modal or banner draws
//! itself over the window, an embedded scene fills the element that holds it.

mod check;
mod draw;
mod event;
mod fonts;
mod host_style;
mod paint_order;
mod presentation;
mod scene_view;
mod services;
mod style;

pub use airship_ui::{HostPatch, HostShade};
pub use check::{NotDisplayable, Obstacle, can_display, can_display_in};
pub use event::SceneViewEvent;
pub use host_style::HostStyle;
pub use paint_order::HostPlace;
pub use scene_view::{SceneOptions, SceneView};
pub use services::{HostArea, HostAreaFollower};
pub use services::{HostNeed, HostView, SceneServices, VideoPlayer};

pub use airship_ui::{FocusRing, ScrollbarColors, ScrollbarWidth};

/// Binds the keys of the controls. Call it once, before the first scene shows.
pub fn init(cx: &mut gpui::App) {
    airship_ui::init(cx);
}
