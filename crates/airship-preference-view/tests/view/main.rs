//! Uses a preference center the way a person would, in GPUI's headless test windows.
// GPUI knows no element by name in a release build. See "Headless tests" in docs/gpui-notes.md.
#![cfg(debug_assertions)]
#![allow(clippy::unwrap_used)]

mod addresses;
mod choosing;
mod content;
mod fake;
mod keyboard;
mod layout;
mod loading;
mod screen;

use serde_json::{Value, json};

/// A center with one section that holds `items`.
pub fn center(items: Value) -> Value {
    json!({
        "id": "prefs",
        "display": { "name": "Stay in touch", "description": "Choose what you hear about." },
        "sections": [{ "type": "section", "id": "main", "items": items }]
    })
}

pub fn channel(list: &str, name: &str) -> Value {
    json!({
        "type": "channel_subscription", "id": format!("item-{list}"), "subscription_id": list,
        "display": { "name": name, "description": format!("About {list}") }
    })
}

pub fn contact(list: &str, name: &str, scopes: &[&str]) -> Value {
    json!({
        "type": "contact_subscription", "id": format!("item-{list}"), "subscription_id": list,
        "scopes": scopes, "display": { "name": name }
    })
}

/// A list with one chip for apps and one for email and text messages.
pub fn group(list: &str, name: &str) -> Value {
    json!({
        "type": "contact_subscription_group", "id": format!("item-{list}"),
        "subscription_id": list, "display": { "name": name },
        "components": [
            { "scopes": ["app"], "display": { "name": "In the app" } },
            { "scopes": ["email", "sms"], "display": { "name": "Mail and text" } }
        ]
    })
}

pub fn alert(name: &str, status: &str) -> Value {
    json!({
        "type": "alert", "id": "alert",
        "display": { "name": name, "description": "You will miss news.", "icon": screen::ICON },
        "conditions": [{ "type": "notification_opt_in", "when_status": status }],
        "button": {
            "text": "Turn on", "content_description": "Turn on notifications",
            "actions": { "enable_feature": "user_notifications" }
        }
    })
}
