use std::{sync::Arc, time::Duration};

use airship::{
    DisplayOutcome, EmbeddedMessage, InAppMessage, SceneSession, Scenes,
    layout::{
        environment::Environment,
        model::{AirshipLayout, NodeId, View, ViewKind},
        scene::{InputToValidate, SceneEffect, SceneEvent, SceneState, ValidationRequestId},
    },
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

/// A layout that shows nothing but `view`.
pub fn layout(view: Value) -> Value {
    json!({
        "version": 1,
        "presentation": {
            "type": "modal",
            "default_placement": { "size": { "width": "100%", "height": "100%" } },
        },
        "view": view,
    })
}

/// A layout as pushes and actions carry it.
pub fn packed_layout(view: Value) -> String {
    let layout = layout(view).to_string();
    STANDARD.encode(miniz_oxide::deflate::compress_to_vec(layout.as_bytes(), 6))
}

/// A schedule that shows `view` whenever the user opens `screen`.
pub fn scene_on_screen(screen: &str, view: Value) -> Value {
    json!({
        "id": format!("scene-on-{screen}"),
        "type": "in_app_message",
        "created": "2026-01-05T09:00:00",
        "last_updated": "2026-01-05T09:00:00",
        "limit": 0,
        "triggers": [{
            "id": "opened", "type": "screen", "goal": 1,
            "predicate": { "value": { "equals": screen } },
        }],
        "reporting_context": { "content_types": ["scene"] },
        "message": {
            "name": screen, "display_type": "layout", "display": { "layout": layout(view) },
        },
    })
}

type Close = Box<dyn FnOnce(DisplayOutcome) + Send>;

/// A scene on screen, connected to the SDK the way a view connects it.
pub struct OpenScene {
    state: SceneState,
    session: SceneSession,
    close: Option<Close>,
    /// Inputs to validate, oldest first.
    pub checks: Vec<(ValidationRequestId, InputToValidate)>,
}

impl OpenScene {
    pub fn new(
        message: &InAppMessage,
        session: SceneSession,
        close: impl FnOnce(DisplayOutcome) + Send + 'static,
    ) -> Self {
        let layout = AirshipLayout::from_value(message.display["layout"].clone()).unwrap();
        let mut scene = Self {
            state: SceneState::new(Arc::new(layout), Environment::default(), "seed"),
            session,
            close: Some(Box::new(close)),
            checks: Vec::new(),
        };
        scene.send(SceneEvent::Displayed);
        scene
    }

    pub fn embedded(scenes: &Scenes, message: &EmbeddedMessage) -> Self {
        let session = scenes.embedded_session(message);
        let shown = message.clone();
        Self::new(&message.message.message, session, move |outcome| {
            shown.dismiss(outcome);
        })
    }

    pub fn is_open(&self) -> bool {
        self.close.is_some()
    }

    pub fn send(&mut self, event: SceneEvent) {
        for effect in self.state.apply(event) {
            self.carry_out(effect);
        }
    }

    pub fn tap(&mut self, name: &str) {
        self.send(SceneEvent::Tapped(self.view(name)));
    }

    /// Lets time pass for the scene.
    pub fn wait(&mut self, tenths: usize) {
        for _ in 0..tenths {
            self.send(SceneEvent::Tick(Duration::from_millis(100)));
        }
    }

    pub fn type_text(&mut self, input: &str, text: &str) {
        self.send(SceneEvent::TextChanged {
            input: self.view(input),
            text: text.into(),
        });
    }

    pub fn view(&self, name: &str) -> NodeId {
        let mut found = None;
        self.state.layout().view.walk(&mut |view| {
            if name_of(view) == Some(name) {
                found.get_or_insert(view.id);
            }
        });
        found.unwrap_or_else(|| panic!("no view named {name}"))
    }

    fn carry_out(&mut self, effect: SceneEffect) {
        match effect {
            SceneEffect::Report { report, context } => self.session.report(&report, &context),
            SceneEffect::RunActions { actions, context } => {
                self.session.run_actions(&actions, &context);
            }
            SceneEffect::SetAttributes(changes) => self.session.set_attributes(&changes).unwrap(),
            SceneEffect::RegisterChannels(registrations) => {
                self.session.register_channels(registrations);
            }
            SceneEffect::OpenUrl(url) => self.session.open_url(&url),
            SceneEffect::ValidateInput { request, input } => self.checks.push((request, input)),
            SceneEffect::Dismiss { cancel } => {
                let outcome = match cancel {
                    true => DisplayOutcome::Cancelled,
                    false => DisplayOutcome::Finished,
                };
                self.send(SceneEvent::Gone);
                self.close.take().expect("dismissed once")(outcome);
            }
            SceneEffect::ClearFocus | SceneEffect::LoadAsyncView { .. } => {}
            // These scenes run in an app without a model, which is never asked.
            SceneEffect::InferFromText { .. } => {}
        }
    }
}

fn name_of(view: &View) -> Option<&str> {
    match &view.kind {
        ViewKind::Button(it) => Some(&it.identifier),
        ViewKind::Checkbox(it) => it.reporting_value.as_str(),
        ViewKind::Toggle(it) => Some(&it.identifier),
        ViewKind::RadioInput(it) => it.reporting_value.as_str(),
        ViewKind::Score(it) => Some(&it.identifier),
        ViewKind::TextInput(it) => Some(&it.identifier),
        ViewKind::Dropdown(it) => Some(&it.identifier),
        ViewKind::Pager(_) => Some("pager"),
        _ => None,
    }
}
