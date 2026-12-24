use airship_core::config::NotificationDefaults;
use serde_json::{Map, Value};

use crate::actions::PushActions;

/// One Airship web push.
///
/// These fields are read by the hosted web SDK and are confirmed: `push_id` (`send_id` on the
/// wire), `channel_id`, `alert` (`body`), `title`, `icon`, `image`, `require_interaction`,
/// `expires_at_ms` (`expiry`), `buttons` and `actions` (`action`).
///
/// The web SDK never reads `extras`, `tag` or `in_app_message`. Their wire names here are
/// guesses, so check [`raw`](Self::raw) before relying on them.
///
/// A field of the wrong type reads as absent. It does not discard the push.
#[derive(Debug, Clone, PartialEq)]
pub struct PushMessage {
    /// Identifies the send. Pass it on when reporting a click.
    pub push_id: String,
    pub channel_id: String,
    /// `None` for a silent push, which must not show a notification.
    pub alert: Option<String>,
    pub title: Option<String>,
    pub icon: Option<String>,
    pub image: Option<String>,
    /// Keep the notification on screen until the user acts on it.
    pub require_interaction: bool,
    pub expires_at_ms: Option<i64>,
    pub buttons: Vec<PushButton>,
    /// Runs when the body of the notification is clicked.
    pub actions: PushActions,
    /// Unconfirmed: read from `extra` or `extras`.
    pub extras: Map<String, Value>,
    /// Unconfirmed: read from `tag`. A notification replaces an earlier one with the same tag.
    pub tag: Option<String>,
    /// Unconfirmed: read from `in_app` or `in_app_message`, unparsed.
    pub in_app_message: Option<Value>,
    /// The payload as it arrived.
    pub raw: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PushButton {
    pub id: String,
    pub label: String,
    pub icon: Option<String>,
    pub actions: PushActions,
}

impl PushMessage {
    /// `None` when the payload did not come from Airship.
    pub fn parse(payload: Value, defaults: &NotificationDefaults) -> Option<Self> {
        let text = |key: &str| Some(payload.get(key)?.as_str()?.to_owned());
        let filled = |key: &str| text(key).filter(|value| !value.is_empty());
        let default_url = defaults.action_url.as_deref();
        Some(Self {
            push_id: text("send_id")?,
            channel_id: text("channel_id")?,
            alert: filled("body"),
            // An empty title is a choice to show none. An empty icon is not.
            title: text("title").or_else(|| defaults.title.clone()),
            icon: filled("icon").or_else(|| defaults.icon.clone()),
            image: filled("image"),
            require_interaction: payload.get("require_interaction") == Some(&Value::Bool(true)),
            expires_at_ms: payload.get("expiry").and_then(seconds_to_ms),
            buttons: payload
                .get("buttons")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|button| PushButton::parse(button, default_url))
                .collect(),
            actions: PushActions::of_notification(payload.get("action"), default_url),
            extras: ["extra", "extras"]
                .iter()
                .find_map(|key| payload.get(key)?.as_object().cloned())
                .unwrap_or_default(),
            tag: filled("tag"),
            in_app_message: ["in_app", "in_app_message"]
                .iter()
                .find_map(|key| payload.get(key).filter(|value| !value.is_null()).cloned()),
            raw: payload,
        })
    }

    pub fn is_silent(&self) -> bool {
        self.alert.is_none()
    }

    /// Whether a notification for this push should be taken down.
    pub fn is_expired(&self, now_ms: i64) -> bool {
        self.expires_at_ms.is_some_and(|expiry| expiry < now_ms)
    }

    pub fn button(&self, id: &str) -> Option<&PushButton> {
        self.buttons.iter().find(|button| button.id == id)
    }
}

impl PushButton {
    fn parse(button: &Value, default_url: Option<&str>) -> Option<Self> {
        let text = |key: &str| Some(button.get(key)?.as_str()?.to_owned());
        Some(Self {
            id: text("id")?,
            label: text("label")?,
            icon: text("icon").filter(|icon| !icon.is_empty()),
            actions: PushActions::of_button(button.get("actions"), default_url),
        })
    }
}

/// Zero means the push does not expire.
fn seconds_to_ms(value: &Value) -> Option<i64> {
    let ms = (value.as_f64()? * 1000.0) as i64;
    (ms != 0).then_some(ms)
}
