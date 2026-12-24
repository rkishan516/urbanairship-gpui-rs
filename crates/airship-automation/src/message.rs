use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayType {
    /// A scene, described by a layout tree.
    Layout,
    Modal,
    Banner,
    Fullscreen,
    Html,
    /// Left entirely to the host application.
    Custom,
}

/// What to show. `display` is for whoever draws it and stays unread here.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct InAppMessage {
    #[serde(default)]
    pub name: String,
    pub display_type: DisplayType,
    #[serde(default)]
    pub display: Value,
    #[serde(default)]
    pub extra: Option<Value>,
    /// Actions to run once the message was shown.
    #[serde(default)]
    pub actions: Option<Value>,
    #[serde(default)]
    display_behavior: Option<String>,
    #[serde(default = "yes")]
    pub reporting_enabled: bool,
    #[serde(default)]
    pub rendered_locale: Option<Value>,
}

fn yes() -> bool {
    true
}

impl InAppMessage {
    /// The id of the embedded view that shows this message, for messages that are not shown on
    /// top of the app.
    pub fn embedded_id(&self) -> Option<&str> {
        let presentation = self.display.pointer("/layout/presentation")?;
        let is_embedded = self.display_type == DisplayType::Layout
            && presentation.get("type").and_then(Value::as_str) == Some("embedded");
        is_embedded
            .then(|| presentation.get("embedded_id")?.as_str())
            .flatten()
    }

    /// Whether the message skips the queue and the display interval.
    pub fn is_immediate(&self) -> bool {
        self.display_behavior.as_deref() == Some("immediate")
    }
}

/// The actions this platform should run: `platform_action_overrides.web` replaces or, with a
/// null, removes the common ones.
pub fn resolve_actions(actions: &Value) -> Map<String, Value> {
    let Some(actions) = actions.as_object() else {
        return Map::new();
    };
    let mut resolved = actions.clone();
    if let Some(Value::Object(overrides)) = resolved.remove("platform_action_overrides")
        && let Some(Value::Object(web)) = overrides.get("web")
    {
        resolved.extend(web.clone());
    }
    resolved.retain(|_, value| !value.is_null());
    resolved
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn message(json: Value) -> InAppMessage {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn only_layouts_presented_embedded_are_embedded() {
        let display =
            json!({"layout": {"presentation": {"type": "embedded", "embedded_id": "home"}}});
        let layout = message(json!({"display_type": "layout", "display": display}));
        assert_eq!(layout.embedded_id(), Some("home"));
        let custom = message(json!({"display_type": "custom", "display": display}));
        assert_eq!(custom.embedded_id(), None);
        let modal = json!({"layout": {"presentation": {"type": "modal"}}});
        let modal = message(json!({"display_type": "layout", "display": modal}));
        assert_eq!(modal.embedded_id(), None);
    }

    #[test]
    fn platform_overrides_replace_and_remove_actions() {
        let actions = json!({
            "add_tags_action": "a",
            "open_external_url_action": "https://example.com",
            "platform_action_overrides": {
                "ios": {"add_tags_action": "ios"},
                "web": {"open_external_url_action": null, "add_tags_action": "b"},
            },
        });
        let resolved = Value::Object(resolve_actions(&actions));
        assert_eq!(resolved, json!({"add_tags_action": "b"}));
    }
}
