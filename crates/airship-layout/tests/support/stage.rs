//! A scene to act on, with views found by name.

use std::sync::Arc;
use std::time::Duration;

use airship_layout::environment::Environment;
use airship_layout::model::{AirshipLayout, NodeId, View, ViewKind};
use airship_layout::report::Report;
use airship_layout::scene::{InputToValidate, InputVerdict, SceneEffect, SceneEvent, SceneState};
use serde_json::{Map, Value, json};

pub struct Stage {
    pub scene: SceneState,
    /// Everything since the last [`Stage::take`].
    pub effects: Vec<SceneEffect>,
    /// The scene takes its time to leave, so the test itself sends
    /// `SceneEvent::Gone`.
    pub lingers: bool,
}

pub fn layout(view: Value) -> AirshipLayout {
    layout_with("modal", json!({}), view)
}

fn layout_with(presentation: &str, transition: Value, view: Value) -> AirshipLayout {
    let layout = AirshipLayout::from_value(json!({
        "version": 1,
        "presentation": {
            "type": presentation,
            "embedded_id": "slot",
            "default_placement": {
                "size": { "width": "100%", "height": "100%" }, "transition": transition,
                "position": { "horizontal": "center", "vertical": "top" },
            },
        },
        "view": view,
    }))
    .unwrap();
    assert_eq!(layout.unsupported_views(), Vec::<&_>::new());
    layout
}

fn name_of(view: &View) -> Option<&str> {
    match &view.kind {
        ViewKind::Label(it) => Some(&it.text),
        ViewKind::Button(it) => Some(&it.identifier),
        ViewKind::Toggle(it) => Some(&it.identifier),
        ViewKind::ToggleLayout(it) => Some(&it.identifier),
        ViewKind::Checkbox(it) => it.reporting_value.as_str(),
        ViewKind::RadioInput(it) => it.reporting_value.as_str(),
        ViewKind::Score(it) => Some(&it.identifier),
        ViewKind::TextInput(it) => Some(&it.identifier),
        ViewKind::Dropdown(it) => Some(&it.identifier),
        ViewKind::Pager(_) => Some("pager"),
        ViewKind::Media(it) => it.identifier.as_deref(),
        ViewKind::WebView(it) => Some(&it.url),
        ViewKind::AsyncViewController(it) => Some(&it.identifier),
        ViewKind::Grid(it) => Some(&it.identifier),
        ViewKind::LinearLayout(it) => it.identifier.as_deref(),
        ViewKind::CustomView(it) => Some(&it.name),
        _ => None,
    }
}

pub fn find(view: &View, name: &str) -> Option<NodeId> {
    let mut found = None;
    view.walk(&mut |it| {
        if name_of(it) == Some(name) {
            found.get_or_insert(it.id);
        }
    });
    found
}

impl Stage {
    /// On screen, with the effects of that dropped.
    pub fn new(view: Value) -> Self {
        let mut stage = Self::waiting(view);
        stage.send(SceneEvent::Displayed);
        stage.effects.clear();
        stage
    }

    /// Not on screen yet.
    pub fn waiting(view: Value) -> Self {
        Self::with_transition(json!({}), view)
    }

    pub fn with_transition(transition: Value, view: Value) -> Self {
        Self::presented("modal", transition, view)
    }

    pub fn presented(presentation: &str, transition: Value, view: Value) -> Self {
        let layout = Arc::new(layout_with(presentation, transition, view));
        Self {
            scene: SceneState::new(layout, Environment::default(), "seed"),
            effects: Vec::new(),
            lingers: false,
        }
    }

    pub fn id(&self, name: &str) -> NodeId {
        find(&self.scene.layout().view, name).unwrap_or_else(|| panic!("no view named {name}"))
    }

    pub fn send(&mut self, event: SceneEvent) {
        let effects = self.scene.apply(event);
        let leaves = effects
            .iter()
            .any(|it| matches!(it, SceneEffect::Dismiss { .. }));
        self.effects.extend(effects);
        if leaves && !self.lingers {
            self.effects.extend(self.scene.apply(SceneEvent::Gone));
        }
    }

    pub fn tap(&mut self, name: &str) {
        self.send(SceneEvent::Tapped(self.id(name)));
    }

    /// Taps a button that validates its form, and waits until that is over,
    /// also when a text was typed just before.
    pub fn tap_and_validate(&mut self, name: &str) {
        self.tap(name);
        self.wait(2.0);
    }

    pub fn type_text(&mut self, name: &str, text: &str) {
        self.send(SceneEvent::TextChanged {
            input: self.id(name),
            text: text.into(),
        });
    }

    pub fn wait(&mut self, seconds: f64) {
        self.send(SceneEvent::Tick(Duration::from_secs_f64(seconds)));
    }

    pub fn is_visible(&self, name: &str) -> bool {
        self.scene.is_visible(self.id(name))
    }

    pub fn is_enabled(&self, name: &str) -> bool {
        self.scene.is_enabled(self.id(name))
    }

    pub fn state(&self, name: &str) -> &Value {
        self.scene.context(self.id(name))
    }

    pub fn take(&mut self) -> Vec<SceneEffect> {
        std::mem::take(&mut self.effects)
    }

    /// Drops the effects and returns the reports among them, in the shape
    /// `[event type, body]`.
    pub fn take_reports(&mut self) -> Vec<Value> {
        self.take()
            .into_iter()
            .filter_map(|it| match it {
                SceneEffect::Report { report, .. } => Some(reported(&report)),
                _ => None,
            })
            .collect()
    }

    pub fn take_report_types(&mut self) -> Vec<String> {
        self.take_reports()
            .into_iter()
            .map(|it| it[0].as_str().unwrap().to_owned())
            .collect()
    }

    pub fn take_actions(&mut self) -> Vec<Map<String, Value>> {
        self.take()
            .into_iter()
            .filter_map(|it| match it {
                SceneEffect::RunActions { actions, .. } => Some(actions),
                _ => None,
            })
            .collect()
    }

    /// Answers the check that the scene asked for last.
    pub fn answer_check(&mut self, verdict: InputVerdict) -> InputToValidate {
        let asked = self.effects.iter().rev().find_map(|it| match it {
            SceneEffect::ValidateInput { request, input } => Some((*request, input.clone())),
            _ => None,
        });
        let (request, input) = asked.expect("a check to answer");
        self.effects.clear();
        self.send(SceneEvent::InputValidated { request, verdict });
        input
    }
}

pub fn reported(report: &Report) -> Value {
    json!([report.event_type(), report.body()])
}

/// A vertical list.
pub fn column(views: Vec<Value>) -> Value {
    let items: Vec<_> = views
        .into_iter()
        .map(|view| json!({ "size": { "width": "100%", "height": "auto" }, "view": view }))
        .collect();
    json!({ "type": "linear_layout", "direction": "vertical", "items": items })
}

fn merged(mut base: Value, extra: Value) -> Value {
    let Value::Object(extra) = extra else {
        panic!("not an object");
    };
    base.as_object_mut().unwrap().extend(extra);
    base
}

pub fn black() -> Value {
    json!({ "default": { "type": "hex", "hex": "#000000", "alpha": 1 } })
}

pub fn label(text: &str, extra: Value) -> Value {
    let label = json!({
        "type": "label",
        "text": text,
        "text_appearance": { "font_size": 14, "color": black(), "alignment": "start" },
    });
    merged(label, extra)
}

pub fn button(identifier: &str, extra: Value) -> Value {
    let button = json!({
        "type": "label_button",
        "identifier": identifier,
        "label": label(&format!("{identifier} label"), json!({})),
    });
    merged(button, extra)
}

/// A button that sets state.
pub fn setter(identifier: &str, key: &str, value: Value) -> Value {
    let action = json!({ "type": "set", "key": key, "value": value });
    button(
        identifier,
        json!({ "event_handlers": [{ "type": "tap", "state_actions": [action] }] }),
    )
}

pub fn with_state(view: Value) -> Value {
    json!({ "type": "state_controller", "view": view })
}

pub fn key_equals(key: &str, value: Value) -> Value {
    json!({ "key": key, "value": { "equals": value } })
}

/// A checkbox style, for any input that needs one.
pub fn style() -> Value {
    let binding = json!({ "shapes": [] });
    json!({ "type": "checkbox", "bindings": { "selected": binding, "unselected": binding } })
}
