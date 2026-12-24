//! Airship for GPUI apps: in-app messages, embedded views, notifications, preference centers and
//! forms, on top of everything the headless SDK can do.
//!
//! Call [`init`] once, and put an [`AirshipLayer`] into each window that may show messages.
//!
//! ```no_run
//! use airship_gpui::{AirshipLayer, Config, Credential, Options};
//! use gpui::{App, Context, Entity, Window, WindowOptions, div, prelude::*};
//!
//! struct Shop {
//!     airship: Entity<AirshipLayer>,
//! }
//!
//! impl Render for Shop {
//!     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
//!         div().size_full().child("Your app").child(self.airship.clone())
//!     }
//! }
//!
//! fn open(cx: &mut App) -> airship_gpui::Result<()> {
//!     let config = Config::builder("app key", Credential::Token("token".into()))
//!         .storage_dir("airship-data")
//!         .build()?;
//!     airship_gpui::init(
//!         Options::new(config).system_notifications("com.example.shop", "Shop"),
//!         cx,
//!     )?;
//!     cx.open_window(WindowOptions::default(), |window, cx| {
//!         cx.new(|cx| Shop {
//!             airship: cx.new(|cx| AirshipLayer::new(window, cx)),
//!         })
//!     })
//!     .detach();
//!     Ok(())
//! }
//! ```
//!
//! # Using the SDK
//!
//! [`AirshipExt::airship`] gives the running SDK in every `App` and `Context`. Its futures need
//! no tokio and may be awaited in any GPUI task:
//!
//! ```no_run
//! use airship_gpui::{AirshipExt, CustomEvent};
//!
//! fn signed_in(user: String, cx: &mut gpui::App) {
//!     let airship = cx.airship().clone();
//!     cx.spawn(async move |_| {
//!         airship.create().await?;
//!         airship.contact().identify(&user).await?;
//!         airship.analytics().track(CustomEvent::new("signed_in")).await?;
//!         Ok::<_, airship_gpui::Error>(())
//!     })
//!     .detach();
//! }
//! ```
//!
//! # What the app adds
//!
//! - [`EmbeddedView`] shows the messages for one place in the app.
//! - [`preference_center()`] is a page for the app's settings. Actions that open a preference
//!   center show it on top of the window, unless [`Options::on_open_preference_center`] says
//!   otherwise.
//! - [`subscription_form`], [`subscription_modal`] and [`opt_in_prompt`] ask for addresses and
//!   for permission to notify. Their options are in [`forms`].
//! - [`Options`] has a hook for each thing the app may want to do itself, and
//!   [`SceneExtensions`] for the custom, web and video views inside messages.
//!
//! The SDK follows the windows: it is in the foreground while one of them is active, and has a
//! moment to send what is queued when the app quits.

mod embedded;
mod foreground;
mod forms_wiring;
mod host;
mod images;
mod layer;
mod lifecycle;
mod notifications;
mod options;
mod preferences;
mod presence;
mod renderer;
mod scene;
mod sdk;
mod slot;
mod stage;

pub use airship::*;
pub use airship_forms as forms;
pub use airship_preference_view as preference_view;
pub use airship_scene_view as scene_view;
pub use airship_ui as ui;

pub use embedded::{EmbeddedView, EmbeddedViewEvent};
pub use forms_wiring::{opt_in_prompt, subscription_form, subscription_modal};
pub use layer::AirshipLayer;
pub use notifications::handle_notification_response;
pub use options::{Notifications, Options, SceneExtensions, Words};
pub use preferences::{open_preference_center, preference_center};
pub use sdk::{AirshipExt, init};
