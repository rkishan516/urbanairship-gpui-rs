//! The `preference_forms` payload as sent by Airship.

use std::collections::{BTreeMap, BTreeSet};

use airship_core::seams::RemoteDataSnapshot;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::json::{items, lenient_default, lenient_items, lenient_option};

/// A screen where people choose what they hear about, as configured in the Airship dashboard.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PreferenceCenter {
    pub id: String,
    #[serde(default, deserialize_with = "lenient_default")]
    pub display: Display,
    #[serde(default, deserialize_with = "lenient_items")]
    pub sections: Vec<Section>,
    #[serde(default, deserialize_with = "lenient_default")]
    pub options: Options,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Show the channel's own subscriptions as app subscriptions of the contact.
    #[serde(deserialize_with = "lenient_default")]
    pub merge_channel_data_to_contact: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Display {
    #[serde(deserialize_with = "lenient_option")]
    pub name: Option<String>,
    #[serde(deserialize_with = "lenient_option")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Section {
    #[serde(rename = "section")]
    Items(ItemSection),
    /// A small heading between sections.
    LabeledSectionBreak(LabeledSectionBreak),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ItemSection {
    pub id: String,
    #[serde(default, deserialize_with = "lenient_default")]
    pub display: Display,
    #[serde(default, deserialize_with = "lenient_items")]
    pub items: Vec<Item>,
    #[serde(default, deserialize_with = "lenient_items")]
    pub conditions: Vec<Condition>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LabeledSectionBreak {
    pub id: String,
    #[serde(default, deserialize_with = "lenient_default")]
    pub display: Display,
    #[serde(default, deserialize_with = "lenient_items")]
    pub conditions: Vec<Condition>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Item {
    ChannelSubscription(ChannelSubscription),
    ContactSubscription(ContactSubscription),
    ContactSubscriptionGroup(ContactSubscriptionGroup),
    Alert(Alert),
    ContactManagement(Box<ContactManagement>),
}

/// One toggle for a subscription list of this channel.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChannelSubscription {
    pub id: String,
    #[serde(rename = "subscription_id")]
    pub list_id: String,
    #[serde(default, deserialize_with = "lenient_default")]
    pub display: Display,
    #[serde(default, deserialize_with = "lenient_items")]
    pub conditions: Vec<Condition>,
}

/// One toggle for a subscription list of the contact, in every scope at once.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContactSubscription {
    pub id: String,
    #[serde(rename = "subscription_id")]
    pub list_id: String,
    #[serde(deserialize_with = "known_scopes")]
    pub scopes: BTreeSet<Scope>,
    #[serde(default, deserialize_with = "lenient_default")]
    pub display: Display,
    #[serde(default, deserialize_with = "lenient_items")]
    pub conditions: Vec<Condition>,
}

/// One subscription list of the contact with a chip for each group of scopes.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContactSubscriptionGroup {
    pub id: String,
    #[serde(rename = "subscription_id")]
    pub list_id: String,
    #[serde(default, deserialize_with = "lenient_items")]
    pub components: Vec<GroupComponent>,
    #[serde(default, deserialize_with = "lenient_default")]
    pub display: Display,
    #[serde(default, deserialize_with = "lenient_items")]
    pub conditions: Vec<Condition>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GroupComponent {
    #[serde(deserialize_with = "known_scopes")]
    pub scopes: BTreeSet<Scope>,
    #[serde(default, deserialize_with = "lenient_default")]
    pub display: Display,
}

/// Where a contact receives messages for a subscription list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    App,
    Web,
    Email,
    Sms,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Web => "web",
            Self::Email => "email",
            Self::Sms => "sms",
        }
    }
}

/// The contact's subscriptions, by list id.
pub type ContactLists = BTreeMap<String, BTreeSet<Scope>>;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Alert {
    pub id: String,
    #[serde(default, deserialize_with = "lenient_default")]
    pub display: AlertDisplay,
    #[serde(default, deserialize_with = "lenient_option")]
    pub button: Option<AlertButton>,
    #[serde(default, deserialize_with = "lenient_items")]
    pub conditions: Vec<Condition>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AlertDisplay {
    /// Image URL.
    #[serde(deserialize_with = "lenient_option")]
    pub icon: Option<String>,
    #[serde(deserialize_with = "lenient_option")]
    pub name: Option<String>,
    #[serde(deserialize_with = "lenient_option")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AlertButton {
    pub text: String,
    #[serde(default, deserialize_with = "lenient_option")]
    pub content_description: Option<String>,
    /// Airship actions to run, by action name.
    #[serde(default, deserialize_with = "lenient_default")]
    pub actions: Map<String, Value>,
}

/// Shows when the state of this installation matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    NotificationOptIn(OptInStatus),
    /// A condition from a newer server. It never matches.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptInStatus {
    OptIn,
    OptOut,
}

impl<'de> Deserialize<'de> for Condition {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if value["type"] != "notification_opt_in" {
            return Ok(Self::Unknown);
        }
        Ok(OptInStatus::deserialize(&value["when_status"])
            .map_or(Self::Unknown, Self::NotificationOptIn))
    }
}

/// Lets people see, add and remove the addresses Airship messages them on.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContactManagement {
    pub id: String,
    #[serde(flatten)]
    pub registration: Registration,
    #[serde(default, deserialize_with = "lenient_default")]
    pub display: Display,
    /// Absent when addresses cannot be added here.
    #[serde(default, deserialize_with = "lenient_option")]
    pub add: Option<ManagementAction>,
    /// Absent when addresses cannot be removed here.
    #[serde(default, deserialize_with = "lenient_option")]
    pub remove: Option<ManagementAction>,
    /// Shown in place of an empty address list.
    #[serde(default, deserialize_with = "lenient_option")]
    pub empty_message: Option<String>,
    #[serde(default, deserialize_with = "lenient_items")]
    pub conditions: Vec<Condition>,
}

/// The kind of address and what its form needs.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "platform",
    content = "registration_options",
    rename_all = "snake_case"
)]
pub enum Registration {
    Sms(SmsOptions),
    Email(EmailOptions),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SmsOptions {
    #[serde(deserialize_with = "lenient_items")]
    pub senders: Vec<SmsSender>,
    #[serde(default, deserialize_with = "lenient_option")]
    pub country_label: Option<String>,
    #[serde(default, deserialize_with = "lenient_option")]
    pub msisdn_label: Option<String>,
    #[serde(default, deserialize_with = "lenient_option")]
    pub resend: Option<Resend>,
    #[serde(default, deserialize_with = "lenient_default")]
    pub error_messages: ErrorMessages,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SmsSender {
    pub sender_id: String,
    /// Dialling prefix, such as `+44`.
    pub country_calling_code: String,
    /// The country, for a picker.
    pub display_name: String,
    #[serde(default, deserialize_with = "lenient_option")]
    pub placeholder_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EmailOptions {
    #[serde(default, deserialize_with = "lenient_option")]
    pub address_label: Option<String>,
    #[serde(default, deserialize_with = "lenient_option")]
    pub placeholder_text: Option<String>,
    /// Sent with the registration of a new address.
    #[serde(default, deserialize_with = "lenient_option")]
    pub properties: Option<Map<String, Value>>,
    #[serde(default, deserialize_with = "lenient_option")]
    pub resend: Option<Resend>,
    #[serde(default, deserialize_with = "lenient_default")]
    pub error_messages: ErrorMessages,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ErrorMessages {
    /// The address is not a valid one.
    #[serde(deserialize_with = "lenient_option")]
    pub invalid: Option<String>,
    #[serde(rename = "default", deserialize_with = "lenient_option")]
    pub other: Option<String>,
}

/// How to resend the message that confirms a new address.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Resend {
    /// Seconds to wait before the button becomes available.
    pub interval: u64,
    /// Shown next to an address that is not confirmed yet.
    pub message: String,
    pub button: PromptButton,
    #[serde(default, deserialize_with = "lenient_option")]
    pub on_success: Option<ActionMessage>,
}

/// A button and the prompt it opens.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ManagementAction {
    pub button: ActionButton,
    pub view: Prompt,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ActionButton {
    /// Absent for buttons that show an icon only.
    #[serde(default, deserialize_with = "lenient_option")]
    pub text: Option<String>,
    #[serde(default, deserialize_with = "lenient_option")]
    pub content_description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Prompt {
    pub display: PromptDisplay,
    pub submit_button: PromptButton,
    #[serde(default, deserialize_with = "lenient_option")]
    pub close_button: Option<ActionButton>,
    #[serde(default, deserialize_with = "lenient_option")]
    pub cancel_button: Option<PromptButton>,
    /// Shown after the prompt is submitted.
    #[serde(default, deserialize_with = "lenient_option")]
    pub on_submit: Option<ActionMessage>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PromptDisplay {
    pub title: String,
    #[serde(default, deserialize_with = "lenient_option")]
    pub description: Option<String>,
    /// Markdown.
    #[serde(default, deserialize_with = "lenient_option")]
    pub footer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PromptButton {
    pub text: String,
    #[serde(default, deserialize_with = "lenient_option")]
    pub content_description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ActionMessage {
    pub name: String,
    #[serde(default, deserialize_with = "lenient_option")]
    pub description: Option<String>,
    pub button: PromptButton,
}

impl Section {
    pub(super) fn conditions(&self) -> &[Condition] {
        match self {
            Self::Items(section) => &section.conditions,
            Self::LabeledSectionBreak(section) => &section.conditions,
        }
    }
}

impl Item {
    pub fn id(&self) -> &str {
        match self {
            Self::ChannelSubscription(item) => &item.id,
            Self::ContactSubscription(item) => &item.id,
            Self::ContactSubscriptionGroup(item) => &item.id,
            Self::Alert(item) => &item.id,
            Self::ContactManagement(item) => &item.id,
        }
    }

    pub(super) fn conditions(&self) -> &[Condition] {
        match self {
            Self::ChannelSubscription(item) => &item.conditions,
            Self::ContactSubscription(item) => &item.conditions,
            Self::ContactSubscriptionGroup(item) => &item.conditions,
            Self::Alert(item) => &item.conditions,
            Self::ContactManagement(item) => &item.conditions,
        }
    }
}

fn known_scopes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeSet<Scope>, D::Error> {
    let scopes: Vec<Scope> = lenient_items(deserializer)?;
    if scopes.is_empty() {
        return Err(serde::de::Error::custom("no scope this SDK knows"));
    }
    Ok(scopes.into_iter().collect())
}

pub(super) fn preference_centers(snapshot: &RemoteDataSnapshot) -> Vec<PreferenceCenter> {
    #[derive(Deserialize)]
    struct Wire {
        form: PreferenceCenter,
    }
    snapshot
        .of_type("preference_forms")
        .flat_map(|payload| items::<Wire>(&payload.data["preference_forms"]))
        .map(|wire| wire.form)
        .collect()
}
