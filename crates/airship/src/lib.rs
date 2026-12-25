//! The Airship SDK without a user interface.
//!
//! [`Airship`] wires all parts together and is the only thing an app has to create. The app
//! provides what only it can do: a [`Renderer`] for in-app messages, an [`AppHost`] for URLs and
//! the clipboard, and notifications for [`PushEvent`]s.
//!
//! ```no_run
//! # async fn example() -> airship::Result<()> {
//! use airship::{Airship, Config, Credential, CustomEvent};
//!
//! let config = Config::builder("app key", Credential::Token("token".into()))
//!     .storage_dir("airship-data")
//!     .build()?;
//! let airship = Airship::builder(config).build()?;
//! airship.start();
//! airship.foreground();
//! airship.create().await?;
//! airship.contact().identify("ada").await?;
//! airship.analytics().track(CustomEvent::new("signed_in")).await?;
//! # Ok(())
//! # }
//! ```

mod actions;
mod airship;
mod audience;
mod builder;
mod embedded;
mod navigation;
mod preferences;
mod push;
mod scene;
mod schedules;

pub use actions::{Action, ActionContext, ActionOutcome, Actions};
pub use airship::{Airship, Components, WeakAirship};
pub use builder::AirshipBuilder;
pub use embedded::EmbeddedViews;
pub use navigation::{AppHost, NavigationHandler, RouterNavigation, is_plain_web_link};
pub use preferences::PreferenceCenters;
pub use push::NotificationPermission;
pub use push::{Push, PushEvent};
pub use scene::{SceneSession, Scenes};

pub use airship_analytics::{
    Analytics, AssociatedIdentifiers, AssociatedIdentifiersEditor, CustomEvent, Tracked, templates,
};
pub use airship_automation::{
    CustomMessageDelegate, DisplayDelegate, DisplayOutcome, DisplayType, EmbeddedMessage,
    InAppAutomation, InAppMessage, InAppReporter, MessageDetails, PreparedMessage, Renderer,
    Resolution, ScheduleState, ScheduleStatus,
};
pub use airship_channel::{
    AssociatedChannel, AttributeEditor, AttributeMutation, AttributeValue, AudienceEdits, Channel,
    ChannelPlatform, ChannelSubscriptions, CommercialConsent, Contact, ContactChannel,
    ContactConflict, ContactSubscriptions, EmailOptions, Scope, ScopedSubscriptionListEditor,
    SmsSender, SmsValidation, SubscriptionAction, SubscriptionListEditor, SubscriptionMutation,
    TagEditor, TagGroupChange, TagGroupMutation, TagMutations, TrackingConsent,
};
pub use airship_core::{
    ChannelId, Clock, Config, ConfigBuilder, ContactId, CoreContext, Error, EventStream, Feature,
    FeatureSet, FileStorage, Locale, LocaleManager, MemoryStorage, NamedUserId, PARITY_VERSION,
    Permission, PermissionDelegate, PermissionStatus, PermissionsManager, PrivacyManager, Result,
    Runtime, Site, Storage, Transport,
    config::{Credential, NotificationDefaults},
    permissions::PermissionChange,
    seams::ContactInfo,
};
/// Reads and runs scenes. Its `Report`s and `LayoutContext` go to a [`SceneSession`].
pub use airship_layout as layout;
pub use airship_push::{
    AutopushTransport, ConnectionState, OpenTarget, PushActions, PushButton, PushMessage,
    PushSubscription, PushTransport, RawPush,
};
/// Definitions of preference centers. [`PreferenceCenters`] here is the wired one.
pub use airship_remote::preference_center;
pub use airship_remote::{FeatureFlag, FeatureFlags, PreferenceCenter, PreferenceCenterState};
