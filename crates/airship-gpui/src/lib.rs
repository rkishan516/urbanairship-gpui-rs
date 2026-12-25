//! Airship for GPUI apps: in-app messages, embedded views, notifications, preference centers and
//! forms, on top of everything the headless SDK can do.
//!
//! Call [`init`] once, and put an [`AirshipLayer`] into each window that may show messages.
//!
//! ```no_run
//! use airship_gpui::ui::FocusScope;
//! use airship_gpui::{AirshipLayer, Config, Credential};
//! use gpui::{App, Context, Entity, Window, WindowOptions, div, prelude::*};
//!
//! struct Shop {
//!     airship: Entity<AirshipLayer>,
//! }
//!
//! impl Render for Shop {
//!     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
//!         div()
//!             .focus_scope()
//!             .size_full()
//!             .child("Your app")
//!             .child(self.airship.clone())
//!     }
//! }
//!
//! fn start_airship(cx: &mut App) -> airship_gpui::Result<()> {
//!     let config = Config::builder("app key", Credential::Token("token".into()))
//!         .storage_dir("airship-data")
//!         .build()?;
//!     airship_gpui::init(config, cx)?;
//!     Ok(())
//! }
//!
//! /// Runs when GPUI has started. The app opens its window even if Airship did not start.
//! fn start(cx: &mut App) {
//!     if let Err(error) = start_airship(cx) {
//!         eprintln!("Airship did not start: {error}");
//!     }
//!     cx.open_window(WindowOptions::default(), |window, cx| {
//!         cx.new(|cx| Shop {
//!             airship: cx.new(|cx| AirshipLayer::new(window, cx)),
//!         })
//!     })
//!     .detach();
//! }
//! ```
//!
//! That is enough for everything but pushes.
//!
//! A GPUI app starts the SDK with [`init`], and not with [`Airship::builder`]. That one is for
//! programs without GPUI: [`AirshipExt::airship`] and [`AirshipLayer`] do not know an SDK that
//! comes from it.
//!
//! # Pushes
//!
//! They need three more things: the VAPID public key of the Airship project, a push server that
//! speaks Mozilla's autopush protocol, and the user's consent. There is no default server, and
//! nobody has confirmed yet that Airship delivers to one of your choice.
//!
//! ```no_run
//! use airship_gpui::{AirshipExt, Config, Credential, Options};
//! # fn open_window(_: &mut gpui::App) {}
//!
//! fn start(cx: &mut gpui::App) -> Result<(), Box<dyn std::error::Error>> {
//!     let config = Config::builder("app key", Credential::Token("token".into()))
//!         .vapid_public_key("VAPID public key")
//!         .storage_dir("airship-data")
//!         .build()?;
//!     let options = Options::new(config)
//!         .push_server("wss://push.example.com".parse()?)
//!         .system_notifications("com.example.shop", "Shop")
//!         .on_open_window(open_window);
//!     airship_gpui::init(options, cx)?;
//!     open_window(cx);
//!     Ok(())
//! }
//!
//! /// Once the user has said yes. [`opt_in_prompt`](airship_gpui::opt_in_prompt) asks.
//! fn notify_me(cx: &mut gpui::App) {
//!     let airship = cx.airship().clone();
//!     cx.spawn(async move |_| airship.push().register().await).detach();
//! }
//! ```
//!
//! Pushes arrive only while the app runs. One that is sent while it does not run waits at the
//! push server and shows at the next start, unless it has expired by then. By default they are
//! notifications of the system on Windows and cards in the window elsewhere, see
//! [`Notifications`]. F6 moves the keyboard to the cards and back, wherever
//! [`FocusScope`](ui::FocusScope) moves it with tab. [`FocusNotifications`] is the action, for
//! another key.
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
//! - [`over_pages`] keeps a menu or a dialog of the app above the web pages in messages.
//!
//! The SDK follows the windows: it is in the foreground while one of them is active, and has a
//! moment to send what is queued when the app quits.

mod embedded;
mod foreground;
mod forms_wiring;
mod host;
mod images;
mod inline_image;
mod layer;
mod lifecycle;
mod notifications;
mod options;
mod pictures;
mod preferences;
mod presence;
mod renderer;
mod scene;
mod sdk;
mod slot;
mod stage;

/// The headless SDK. A GPUI app starts it with [`init`]: `cx.airship()` and [`AirshipLayer`] do
/// not know an SDK from [`Airship::builder`] or [`AirshipBuilder`].
pub use airship::*;
pub use airship_forms as forms;
pub use airship_preference_view as preference_view;
pub use airship_scene_view as scene_view;
pub use airship_ui as ui;
pub use airship_ui::over_pages;

pub use embedded::{EmbeddedPlace, EmbeddedSelectors};
pub use embedded::{EmbeddedView, EmbeddedViewEvent};
pub use forms_wiring::{opt_in_prompt, subscription_form, subscription_modal};
pub use layer::AirshipLayer;
pub use notifications::{FocusNotifications, handle_notification_response};
pub use options::{Notifications, Options, SceneExtensions, Words};
pub use preferences::{open_preference_center, preference_center};
pub use scene::{CustomViewDelegate, ShownMessage, message_of, set_custom_view_delegate};
pub use sdk::{AirshipExt, init};

// The examples in the README are doc tests, so that they always compile.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct Readme;
