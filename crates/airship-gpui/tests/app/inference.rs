//! Text of a message that an app puts to a model of its own.

use std::{cell::RefCell, rc::Rc};

use airship_gpui::{SceneExtensions, layout::model::AiInference};
use futures::future::BoxFuture;
use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::support::{App, World};

const PROMPT: &str = "Sort the feedback into one topic.";
const LATE_PARCEL: &str = "About a late parcel";

/// An app whose model finds the same topic in every text.
struct Sorter {
    asked: Rc<RefCell<Vec<(String, String)>>>,
}

impl SceneExtensions for Sorter {
    fn text_model(&self) -> Option<bool> {
        Some(true)
    }

    fn infer_from_text(
        &self,
        text: String,
        inference: AiInference,
    ) -> BoxFuture<'static, Option<Value>> {
        self.asked.borrow_mut().push((text, inference.prompt));
        Box::pin(async { Some(json!("shipping")) })
    }
}

fn black() -> Value {
    json!({ "default": { "type": "hex", "hex": "#000000", "alpha": 1 } })
}

fn label(text: &str) -> Value {
    json!({
        "type": "label",
        "text": text,
        "text_appearance": { "font_size": 14, "color": black() },
    })
}

/// A survey with a text that a model is to sort, and a line that shows once the model has
/// named the topic `shipping`.
fn survey() -> Value {
    let feedback = json!({
        "type": "text_input",
        "identifier": "feedback",
        "input_type": "text_multiline",
        "required": true,
        "text_appearance": { "font_size": 14, "color": black() },
        "ai_inference": {
            "prompt": PROMPT,
            "output_schema": {
                "type": "string", "enum": ["praise", "shipping"],
                "x-ua-report-property": true,
            },
        },
    });
    let mut topic = label(LATE_PARCEL);
    topic["visibility"] = json!({
        "default": false,
        "invert_when_state_matches": {
            "scope": ["$forms", "current", "data", "children", "feedback", "status", "ai"],
            "key": "result",
            "value": { "equals": "shipping" },
        },
    });
    let send = json!({
        "type": "label_button",
        "identifier": "send",
        "label": label("Send"),
        "button_click": ["form_submit"],
    });
    let items = [feedback, topic, send]
        .map(|view| json!({ "size": { "width": "100%", "height": "auto" }, "view": view }));
    json!({
        "type": "form_controller",
        "identifier": "survey",
        "response_type": "user_feedback",
        "submit": "submit_event",
        "view": { "type": "linear_layout", "direction": "vertical", "items": items },
    })
}

impl App {
    /// The answer to `feedback` in the form result that the app sends. This reads the requests
    /// and not what the server kept, because the server of the tests knows only what the Web
    /// SDK sends, and that never has an `ai_inference`.
    fn sends_with_the_form(&mut self) -> Value {
        self.click("send");
        let result = self.until("form result", |app| {
            let sent = app.server.requests_to("/warp9/");
            let mut events = sent.iter().filter_map(|it| it.body.as_array()).flatten();
            events
                .find(|event| event["type"] == "in_app_form_result")
                .cloned()
        });
        result["data"]["forms"]["survey"]["children"]["feedback"].clone()
    }
}

#[gpui::test]
fn a_message_puts_typed_text_to_the_model_of_the_app(cx: &mut TestAppContext) {
    let world = World::with_scene("feedback", survey());
    let asked = Rc::new(RefCell::new(Vec::new()));
    let sorter = Sorter {
        asked: asked.clone(),
    };
    let options = world.options().scene_extensions(sorter);
    let mut app = world.launch_with(options, cx);
    app.open_screen("feedback");
    app.click("feedback");
    app.window.simulate_input("the parcel came late");
    app.until_seen(LATE_PARCEL);
    assert_eq!(
        *asked.borrow(),
        [("the parcel came late".to_owned(), PROMPT.to_owned())]
    );
    assert_eq!(
        app.sends_with_the_form(),
        json!({
            "type": "text_input",
            "value": "the parcel came late",
            "ai_inference": { "result": "success", "output": "shipping" },
        })
    );
}

#[gpui::test]
fn an_app_without_a_model_sends_the_text_alone(cx: &mut TestAppContext) {
    let mut app = World::with_scene("feedback", survey()).launch(cx);
    app.open_screen("feedback");
    app.click("feedback");
    app.window.simulate_input("the parcel came late");
    // Longer than a message waits for the user to type on before it asks a model.
    for _ in 0..6 {
        app.settle();
    }
    assert!(!app.sees(LATE_PARCEL));
    assert_eq!(
        app.sends_with_the_form(),
        json!({ "type": "text_input", "value": "the parcel came late" })
    );
    app.until_events("in_app_form_result", 1);
    app.assert_no_violations();
}
