//! What a form result says about the addresses that the form registers.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::scene::{InputVerdict, SceneEvent};
use serde_json::{Value, json};
use support::form::{form, form_result, sms, submit, text, toggle};
use support::stage::{Stage, button, column};

/// An email input whose address is registered as `registration` says.
fn email(identifier: &str, registration: Value) -> Value {
    let mut input = text(identifier, "email", true);
    input["email_registration"] = registration;
    input
}

/// Types `typed` into an input of a form that checks as the user types. The
/// host accepts it as `validated`.
fn enter(stage: &mut Stage, input: &str, typed: &str, validated: &str) {
    stage.type_text(input, typed);
    stage.wait(1.5);
    stage.answer_check(InputVerdict::Valid(validated.into()));
}

/// The inputs of the form named `survey` as its result has them.
fn reported(stage: &mut Stage) -> Value {
    form_result(stage)["forms"]["survey"]["children"].clone()
}

#[test]
fn an_address_is_reported_with_the_options_that_it_is_registered_with() {
    let newsletter = json!({ "type": "commercial", "commercial_opted_in": true });
    let views = vec![
        email("email", newsletter.clone()),
        text("other", "email", false),
        sms(true),
        submit(),
    ];
    let mut stage = Stage::new(form("immediate", views));
    enter(&mut stage, "email", "a@b.co", "a@b.co");
    enter(&mut stage, "other", "c@d.co", "c@d.co");
    enter(&mut stage, "phone", "5551234567", "15551234567");
    stage.tap_and_validate("send");
    assert_eq!(
        reported(&mut stage),
        json!({
            "email": { "type": "email_input", "value": "a@b.co", "registration": newsletter },
            "other": { "type": "email_input", "value": "c@d.co" },
            "phone": {
                "type": "sms_input",
                "value": "15551234567",
                "registration": { "type": "opt_in", "sender_id": "1234" },
            },
        })
    );
}

#[test]
fn a_number_of_a_country_without_a_sender_is_reported_without_options() {
    let mut stage = Stage::new(form("immediate", vec![sms(true), submit()]));
    let phone = stage.id("phone");
    stage.send(SceneEvent::SmsLocaleSelected {
        input: phone,
        index: 1,
    });
    enter(&mut stage, "phone", "612345678", "33612345678");
    stage.tap_and_validate("send");
    assert_eq!(
        reported(&mut stage),
        json!({ "phone": { "type": "sms_input", "value": "33612345678" } })
    );
}

#[test]
fn the_reported_options_are_those_after_the_overrides_of_the_form() {
    let plain = json!({ "type": "double_opt_in", "properties": { "a": 1 } });
    let views = vec![email("email", plain), toggle("ads", false), submit()];
    let mut controller = form("on_demand", views);
    controller["registration_overrides"] = json!({ "email": [{
        "input_id": "email",
        "when_state_matches": {
            "scope": ["$forms", "current", "data", "children", "ads"],
            "key": "value", "value": { "equals": true },
        },
        "registration": {
            "type": "commercial",
            "commercial_opted_in": { "type": "value", "value": true },
            "properties": { "set": { "b": { "type": "value", "value": 2 } }, "remove": ["a"] },
        },
    }] });
    let mut stage = Stage::new(controller);
    stage.type_text("email", "a@b.co");
    stage.tap("ads");
    stage.tap_and_validate("send");
    stage.answer_check(InputVerdict::Valid("a@b.co".into()));
    assert_eq!(
        reported(&mut stage)["email"]["registration"],
        json!({ "type": "commercial", "commercial_opted_in": true, "properties": { "b": 2 } })
    );
}

#[test]
fn an_address_in_a_child_form_is_reported_with_its_options_too() {
    let receipts = json!({ "type": "transactional" });
    let child = json!({
        "type": "form_controller",
        "identifier": "child",
        "view": column(vec![
            email("email", receipts.clone()),
            button("save", json!({ "button_click": ["form_submit"] })),
        ]),
    });
    let mut stage = Stage::new(form("immediate", vec![child, submit()]));
    enter(&mut stage, "email", "a@b.co", "a@b.co");
    stage.tap("save");
    stage.tap_and_validate("send");
    assert_eq!(
        reported(&mut stage)["child"]["children"],
        json!({
            "email": { "type": "email_input", "value": "a@b.co", "registration": receipts },
        })
    );
}

#[test]
fn the_view_state_does_not_say_how_an_address_is_registered() {
    let receipts = json!({ "type": "transactional" });
    let child = json!({
        "type": "form_controller",
        "identifier": "child",
        "view": column(vec![
            email("inner", receipts.clone()),
            button("save", json!({ "button_click": ["form_submit"] })),
        ]),
    });
    let views = vec![email("email", receipts), child, submit()];
    let mut stage = Stage::new(form("immediate", views));
    enter(&mut stage, "email", "a@b.co", "a@b.co");
    enter(&mut stage, "inner", "c@d.co", "c@d.co");
    stage.tap("save");
    let shown = &stage.state("send")["$forms"]["current"]["data"]["children"];
    let address = json!({ "type": "email_input", "value": "a@b.co" });
    assert_eq!(shown["email"]["status"]["result"], address);
    assert_eq!(shown["email"].get("registration"), None);
    assert_eq!(
        shown["child"]["children"],
        json!({ "inner": { "type": "email_input", "value": "c@d.co" } })
    );
}
