//! GPUI subscription form and push opt-in prompt.
//!
//! [`SubscriptionForm`] asks for an email address or a phone number and stands anywhere in a
//! window. [`SubscriptionModal`] shows one over the window, by hand or by itself.
//! [`OptInPrompt`] asks for push notifications in a banner or behind a bell.
//!
//! [`Theme::style`] changes how a part of them looks. With a [`CustomView`] the app draws a form
//! or a prompt itself, and the rest stays as it is.
//!
//! Call [`airship_ui::init`] once before any of them is shown.

mod address;
mod custom_view;
mod environment;
mod form;
mod i18n;
mod markup;
mod modal;
mod options;
mod prompt;
mod services;
mod text;
mod theme;
mod timing;

pub use address::Country;
pub use custom_view::CustomView;
pub use environment::{Environment, OpenUrl};
pub use form::{FormField, Registration, SubscriptionEvent, SubscriptionForm};
pub use i18n::Translations;
pub use markup::Html;
pub use modal::{Automatic, DisplayPredicate, ModalEvent, ModalOptions, SubscriptionModal};
pub use options::{
    CommercialOptIn, EmailChannel, FormChannels, FormSize, PropertiesProvider, SmsChannel,
    SubscriptionOptions,
};
pub use prompt::{OptInPrompt, PromptEvent, PromptKind, PromptOptions, Suppression};
pub use services::{OptInServices, OptInStatus, SubscriptionServices};
pub use text::{FormString, FormText, PromptString, PromptText};
pub use theme::{Palette, Part, PartStyles, Theme};
pub use timing::Timing;

pub use airship_ui::{Scheme, ToastAlign, ToastEdge};
