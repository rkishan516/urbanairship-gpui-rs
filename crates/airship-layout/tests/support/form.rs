//! Forms and their inputs.

use serde_json::{Value, json};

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
    let binding = json!({ "shapes": [] });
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
