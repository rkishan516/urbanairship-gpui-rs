//! Forms and their inputs.

use airship_layout::scene::FormStatus;
use serde_json::{Map, Value, json};

use super::stage::{Stage, button, column, style};

pub fn form(mode: &str, views: Vec<Value>) -> Value {
    json!({
        "type": "form_controller",
        "identifier": "survey",
        "submit": "submit_event",
        "response_type": "user_feedback",
        "validation_mode": { "type": mode },
        "view": column(views),
    })
}

pub fn submit() -> Value {
    button(
        "send",
        json!({ "button_click": ["form_submit"], "enabled": ["form_validation"] }),
    )
}

pub fn text(identifier: &str, input_type: &str, required: bool) -> Value {
    json!({
        "type": "text_input",
        "identifier": identifier,
        "input_type": input_type,
        "required": required,
        "text_appearance": { "font_size": 14 },
    })
}

pub fn sms(required: bool) -> Value {
    let mut input = text("phone", "sms", required);
    input["locales"] = json!([
        {
            "country_code": "US", "prefix": "+1",
            "registration": { "type": "opt_in", "sender_id": "1234" },
            "validation_hints": { "min_digits": 10, "max_digits": 10 },
        },
        { "country_code": "FR", "prefix": "+33" },
    ]);
    input
}

pub fn toggle(identifier: &str, required: bool) -> Value {
    json!({ "type": "toggle", "identifier": identifier, "required": required, "style": style() })
}

pub fn checkbox(value: &str) -> Value {
    json!({ "type": "checkbox", "reporting_value": value, "style": style() })
}

pub fn radio(value: &str) -> Value {
    json!({
        "type": "radio_input", "reporting_value": value, "attribute_value": value, "style": style()
    })
}

pub fn score(identifier: &str) -> Value {
    let binding = json!({ "shapes": [], "text_appearance": {} });
    json!({
        "type": "score",
        "identifier": identifier,
        "required": true,
        "style": {
            "type": "number_range", "start": 0, "end": 10, "spacing": 2,
            "bindings": { "selected": binding, "unselected": binding },
        },
    })
}

pub fn form_result(stage: &mut Stage) -> Value {
    let reports = stage.take_reports();
    let result = reports.iter().find(|it| it[0] == "in_app_form_result");
    result.expect("a form result")[1].clone()
}

pub const MODES: [&str; 2] = ["on_demand", "immediate"];

/// A button that validates the form, and one that hands it in. The status of the
/// form switches neither off.
pub fn check() -> Value {
    button("check", json!({ "button_click": ["form_validate"] }))
}

pub fn save() -> Value {
    button("save", json!({ "button_click": ["form_submit"] }))
}

pub fn with(mut view: Value, extra: Value) -> Value {
    let Value::Object(extra) = extra else {
        panic!("not an object");
    };
    view.as_object_mut().unwrap().extend(extra);
    view
}

/// Lets a view leave a trace of its validation signals, see [`ran`].
pub fn traced(view: Value) -> Value {
    let name = view["identifier"].as_str().unwrap().to_owned();
    let trace = |signal: &str| {
        json!({ "outcomes": [{
        "type": "airship_action", "actions": { "ran": format!("{name} {signal}") },
    }] })
    };
    with(
        view,
        json!({
            "on_edit": trace("edit"), "on_valid": trace("valid"), "on_error": trace("error"),
        }),
    )
}

/// The signals that ran since the last look, in their order.
pub fn ran(stage: &mut Stage) -> Vec<String> {
    let names = stage.take_actions().into_iter();
    names
        .map(|it| it["ran"].as_str().unwrap().to_owned())
        .collect()
}

pub fn form_status(stage: &Stage, inside: &str) -> FormStatus {
    stage.scene.form_status(stage.id(inside)).unwrap()
}

/// What the state says of the answers of the form around `inside`.
pub fn answers(stage: &Stage, inside: &str) -> Map<String, Value> {
    let data = &stage.state(inside)["$forms"]["current"]["data"];
    data["children"].as_object().unwrap().clone()
}

/// Two pages, and buttons that turn them.
pub fn tour(first: Value, second: Value) -> Value {
    json!({
        "type": "pager_controller", "identifier": "tour",
        "view": column(vec![
            json!({ "type": "pager", "items": [
                { "identifier": "one", "view": first },
                { "identifier": "two", "view": second },
            ] }),
            button("next", json!({ "button_click": ["pager_next"] })),
            button("back", json!({ "button_click": ["pager_previous"] })),
        ]),
    })
}
