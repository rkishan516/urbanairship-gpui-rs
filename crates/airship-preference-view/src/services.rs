use airship_core::Result;
use airship_remote::preference_center::{
    ContactLists, PreferenceCenter, SmsSender, SubscriptionEdit,
};
use async_trait::async_trait;
use gpui::App;
use serde_json::{Map, Value};

/// What a preference center needs from the rest of the SDK.
///
/// The view polls these futures on GPUI's background executor, so work that needs tokio has to hop
/// to its runtime. Every call should end by itself: the view sets no time limit.
#[async_trait]
pub trait PreferenceCenterServices: Send + Sync + 'static {
    /// The current definition, or `None` if there is no preference center with this id.
    async fn center(&self, id: &str) -> Result<Option<PreferenceCenter>>;

    /// The subscription lists of this channel. Asked for only if the center shows them.
    async fn channel_lists(&self) -> Result<Vec<String>>;

    /// The subscription lists of the contact. Asked for only if the center shows them.
    async fn contact_lists(&self) -> Result<ContactLists>;

    /// Applies `edits` in order, all or none. The view never runs two saves at the same time.
    ///
    /// They are for the contact that is current when this is called. Tell the view about another
    /// one with [`PreferenceCenterView::contact_changed`](crate::PreferenceCenterView::contact_changed).
    ///
    /// Once this returns `Ok`, both list methods must answer with the edits included.
    async fn save(&self, edits: Vec<SubscriptionEdit>) -> Result<()>;

    /// Runs the actions of an alert's button, keyed by action name.
    async fn run_actions(&self, actions: Map<String, Value>) -> Result<()>;

    /// Opens a link in the small print of a dialog. By default the system opens it, whatever its
    /// scheme.
    fn open_url(&self, url: &str, cx: &mut App) {
        cx.open_url(url);
    }

    /// Manages the contact's email addresses and phone numbers. `None`, the default, leaves the
    /// items that show them out of the preference center.
    fn contact_channels(&self) -> Option<&dyn ContactChannelServices> {
        None
    }
}

/// The email addresses and phone numbers of the contact that is current when a method is called.
///
/// Each call runs to its end, also if the view is dropped or the contact changes meanwhile.
#[async_trait]
pub trait ContactChannelServices: Send + Sync {
    /// Asked for only if the center shows them.
    async fn list(&self) -> Result<Vec<ContactChannel>>;

    /// Registers an address and adds it to the contact.
    ///
    /// Once this returns [`AddedChannel::Added`], `list` must answer with the address included.
    async fn add(&self, channel: NewContactChannel) -> Result<AddedChannel>;

    /// Sends the message again that asks the person to confirm the address.
    async fn resend_opt_in(&self, channel: ContactChannel) -> Result<()>;

    /// Opts the address out and takes it from the contact. Once this returns `Ok`, `list` must
    /// answer without it.
    async fn remove(&self, channel: ContactChannel) -> Result<()>;
}

/// An email address or phone number of the contact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactChannel {
    pub channel_id: String,
    pub kind: ContactChannelKind,
    /// As it is shown. Airship hides most of it behind asterisks.
    pub address: String,
    /// Whether the person has confirmed that messages may be sent there.
    pub is_opted_in: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactChannelKind {
    Email,
    Sms,
}

/// What the user typed to add an address.
#[derive(Clone, Debug, PartialEq)]
pub enum NewContactChannel {
    /// To register with double opt-in, so that Airship asks for confirmation by email.
    Email {
        address: String,
        properties: Map<String, Value>,
    },
    Sms {
        /// Digits only, with or without the country calling code.
        number: String,
        /// The number to send from, and the country that the user chose.
        sender: SmsSender,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddedChannel {
    Added,
    /// Airship does not take this address. The user is asked to correct it.
    Invalid,
}
