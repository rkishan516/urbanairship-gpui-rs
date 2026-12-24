//! What a push asks the app to do when its notification or one of its buttons is clicked.

use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Map, Value};

/// Upper bound on an inflated scene, so a hostile payload cannot exhaust memory.
const MAX_SCENE_BYTES: usize = 8 * 1024 * 1024;

/// Apply these in the order the web SDK does: record the click, change tags and subscription
/// lists, track the custom event, schedule the scene, then open the target.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PushActions {
    /// `None` leaves the app where it is.
    pub open: Option<OpenTarget>,
    /// Tags for the channel's `device` group.
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
    pub tag_changes: Vec<TagChange>,
    pub subscription_changes: Vec<SubscriptionChange>,
    pub custom_event: Option<PushCustomEvent>,
    pub scene: Option<PushScene>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTarget {
    Url(String),
    /// Bring the app forward. The push names no URL and `NotificationDefaults::action_url` is
    /// not set.
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionSubject {
    Channel,
    Contact,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagChange {
    pub subject: ActionSubject,
    /// False removes the tags.
    pub add: bool,
    pub group: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionChange {
    pub subject: ActionSubject,
    /// False unsubscribes.
    pub subscribe: bool,
    pub list_id: String,
    /// Set for contacts only.
    pub scope: Option<String>,
}

/// The web SDK reports the opened URL as the event's interaction id.
#[derive(Debug, Clone, PartialEq)]
pub struct PushCustomEvent {
    pub name: String,
    pub value: Option<f64>,
    pub properties: Map<String, Value>,
}

/// A scene to show once, the next time the app is in the foreground.
#[derive(Debug, Clone, PartialEq)]
pub struct PushScene {
    pub layout: Value,
    pub reporting_context: Option<Value>,
}

impl PushActions {
    /// Reads the notification's own `action` object, which abbreviates its keys.
    pub(crate) fn of_notification(action: Option<&Value>, default_url: Option<&str>) -> Self {
        let url = ["^u", "^d_a", "^p_a"]
            .iter()
            .find_map(|key| action?.get(key)?.as_str().filter(|url| !url.is_empty()));
        Self {
            open: Some(match url {
                Some(url) => OpenTarget::Url(url.to_owned()),
                None => home(default_url),
            }),
            ..Self::effects(|name| {
                action?.get(match name {
                    Effect::AddTag => "^+t",
                    Effect::RemoveTag => "^-t",
                    Effect::Tags => "^t",
                    Effect::SubscriptionLists => "^sl",
                    Effect::CustomEvent => "^+e",
                    Effect::Scene => "^sc",
                })
            })
        }
    }

    /// Reads a button's `actions` object, which spells its keys out.
    pub(crate) fn of_button(actions: Option<&Value>, default_url: Option<&str>) -> Self {
        let effects = Self::effects(|name| {
            actions?.get(match name {
                Effect::AddTag => "add_tag",
                Effect::RemoveTag => "remove_tag",
                Effect::Tags => "tag_action",
                Effect::SubscriptionLists => "subscription_list",
                Effect::CustomEvent => "add_custom_event",
                Effect::Scene => "scene_action",
            })
        });
        let open = actions.and_then(|actions| actions.get("open"));
        let text = |key| open.and_then(|open| open.get(key)?.as_str());
        let open = match (text("type"), text("content")) {
            (Some("url"), Some(url)) if !url.is_empty() => Some(OpenTarget::Url(url.to_owned())),
            (Some("home"), _) => Some(home(default_url)),
            // A scene needs the app in front to be seen.
            _ => actions
                .and_then(|actions| actions.get("scene_action"))
                .filter(|scene| !scene.is_null())
                .map(|_| home(default_url)),
        };
        Self { open, ..effects }
    }

    fn effects<'a>(get: impl Fn(Effect) -> Option<&'a Value>) -> Self {
        let entries = |effect| get(effect).and_then(Value::as_array).into_iter().flatten();
        Self {
            open: None,
            add_tags: get(Effect::AddTag).map(strings).unwrap_or_default(),
            remove_tags: get(Effect::RemoveTag).map(strings).unwrap_or_default(),
            tag_changes: entries(Effect::Tags).filter_map(tag_change).collect(),
            subscription_changes: entries(Effect::SubscriptionLists)
                .filter_map(subscription_change)
                .collect(),
            custom_event: get(Effect::CustomEvent).and_then(custom_event),
            scene: get(Effect::Scene).and_then(scene),
        }
    }
}

enum Effect {
    AddTag,
    RemoveTag,
    Tags,
    SubscriptionLists,
    CustomEvent,
    Scene,
}

fn home(default_url: Option<&str>) -> OpenTarget {
    default_url.map_or(OpenTarget::App, |url| OpenTarget::Url(url.to_owned()))
}

fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::String(tag) => vec![tag.clone()],
        Value::Array(tags) => tags
            .iter()
            .filter_map(|tag| tag.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn subject(entry: &Value) -> Option<ActionSubject> {
    match entry.get("type")?.as_str()? {
        "channel" => Some(ActionSubject::Channel),
        "contact" => Some(ActionSubject::Contact),
        _ => None,
    }
}

fn tag_change(entry: &Value) -> Option<TagChange> {
    let tags = strings(entry.get("tags")?);
    (!tags.is_empty()).then_some(())?;
    Some(TagChange {
        subject: subject(entry)?,
        add: entry.get("action")?.as_str()? == "add",
        group: entry
            .get("group")
            .and_then(Value::as_str)
            .unwrap_or("device")
            .to_owned(),
        tags,
    })
}

fn subscription_change(entry: &Value) -> Option<SubscriptionChange> {
    let subject = subject(entry)?;
    let scope = match subject {
        ActionSubject::Channel => None,
        // A contact subscription without a scope means nothing to the server.
        ActionSubject::Contact => Some(entry.get("scope")?.as_str()?.to_owned()),
    };
    Some(SubscriptionChange {
        subject,
        subscribe: entry.get("action")?.as_str()? == "subscribe",
        list_id: entry.get("list")?.as_str()?.to_owned(),
        scope,
    })
}

fn custom_event(event: &Value) -> Option<PushCustomEvent> {
    Some(PushCustomEvent {
        name: event.get("name")?.as_str()?.to_owned(),
        value: event.get("value").and_then(|value| match value {
            Value::String(text) => text.parse().ok().filter(|value: &f64| value.is_finite()),
            value => value.as_f64(),
        }),
        properties: event
            .get("properties")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default(),
    })
}

/// `dsl` is a layout as JSON, deflated without a header, then encoded as standard base64.
fn scene(action: &Value) -> Option<PushScene> {
    let deflated = BASE64_STANDARD.decode(action.get("dsl")?.as_str()?).ok()?;
    let json = miniz_oxide::inflate::decompress_to_vec_with_limit(&deflated, MAX_SCENE_BYTES)
        .inspect_err(|error| tracing::warn!(%error, "ignoring an unreadable scene in a push"))
        .ok()?;
    let layout: Value = serde_json::from_slice(&json).ok()?;
    layout.is_object().then(|| PushScene {
        layout,
        reporting_context: action
            .get("reporting_context")
            .filter(|context| !context.is_null())
            .cloned(),
    })
}
