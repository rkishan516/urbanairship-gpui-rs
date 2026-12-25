//! Text inputs that ask a model of the app what the text means.

mod support;

use serde_json::{Value, json};
use support::form::{form, form_result, submit, text};
use support::stage::{Stage, label};

/// A label that shows while the scene knows that the model cannot be used.
fn no_model_hint() -> Value {
    let unavailable = json!({
        "scope": ["$ai", "current", "text_input_inference"],
        "value": { "equals": false },
    });
    label(
        "no model",
        json!({ "visibility": { "default": false, "invert_when_state_matches": unavailable } }),
    )
}

/// A text input that wants its text sorted into a topic.
fn feedback() -> Value {
    let mut input = text("feedback", "text_multiline", true);
    input["ai_inference"] = json!({
        "prompt": "Sort the feedback into one topic.",
        "output_schema": { "type": "string", "enum": ["praise", "shipping", "other"] },
        "additional_context": [
            { "content": "Late parcels are a shipping matter.", "priority": 0 },
            { "content": "Anything else is other." },
        ],
        "subject_hints": { "surface": "feedback_modal" },
    });
    input
}

fn survey() -> Value {
    form("on_demand", vec![no_model_hint(), feedback(), submit()])
}

#[test]
fn a_scene_says_nothing_about_a_model_that_the_app_does_not_have() {
    let mut stage = Stage::new(survey());
    assert_eq!(stage.state("send").get("$ai"), None);
    assert!(!stage.is_visible("no model"));

    stage.type_text("feedback", "the parcel came late");
    stage.wait(5.0);
    assert_eq!(stage.take(), [], "nothing is asked of the app");
    stage.tap("send");
    assert_eq!(
        stage.state("send")["$forms"]["current"]["data"]["children"]["feedback"]["status"],
        json!({
            "type": "valid",
            "result": { "type": "text_input", "value": "the parcel came late" },
        })
    );
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"],
        json!({ "feedback": { "type": "text_input", "value": "the parcel came late" } })
    );
}
