//! GPUI preference center.
//!
//! [`PreferenceCenterView`] draws one preference center and saves what the user chooses. It reaches
//! Airship only through [`PreferenceCenterServices`], which the host's glue implements.
//!
//! Items that manage the contact's email addresses and phone numbers appear if the glue also has
//! [`ContactChannelServices`].

mod ledger;
mod rows;
mod services;
mod text;
mod theme;
mod view;

pub use airship_remote::preference_center::{
    ConditionState, ContactLists, PreferenceCenter, Scope, SmsSender, SubscriptionEdit,
};
pub use services::{
    AddedChannel, ContactChannel, ContactChannelKind, ContactChannelServices, NewContactChannel,
    PreferenceCenterServices,
};
pub use text::PreferenceCenterText;
pub use theme::{
    FontSpec, PreferenceCenterColors, PreferenceCenterFonts, PreferenceCenterSpacing,
    PreferenceCenterTheme,
};
pub use view::{LoadFailure, PreferenceCenterEvent, PreferenceCenterView};
