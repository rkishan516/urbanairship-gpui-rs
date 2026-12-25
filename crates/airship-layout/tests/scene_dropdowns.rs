//! The dropdown: where its options come from, and what choosing and clearing
//! does.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::model::ViewKind;
use airship_layout::scene::{SceneEffect, SceneEvent};
use serde_json::{Value, json};
use support::form::{form, form_result, submit};
use support::stage::Stage;

fn dropdown(identifier: &str, options: Value, extra: Value) -> Value {
    let mut view = json!({
        "type": "dropdown_input",
        "identifier": identifier,
        "text_appearance": { "font_size": 14 },
        "options": options,
    });
    let Value::Object(extra) = extra else {
        panic!("not an object");
    };
    view.as_object_mut().unwrap().extend(extra);
    view
}

fn sizes() -> Value {
    json!([
        { "reporting_value": "s", "label": "Small", "attribute_value": "small" },
        { "reporting_value": "m", "label": "Medium", "attribute_value": "medium" },
        { "reporting_value": "l", "label": "Large", "attribute_value": "large" },
    ])
}

/// The options as Airship writes them.
fn listed(options: Value) -> Value {
    json!({ "type": "default", "options": options })
}

/// The labels of a dropdown in the order in which it shows them.
fn labels(stage: &Stage, name: &str) -> Vec<String> {
    let id = stage.id(name);
    let view = stage.scene.view(id).unwrap();
    let ViewKind::Dropdown(dropdown) = &view.kind else {
        panic!("{name} is not a dropdown");
    };
    let order = stage.scene.item_order(id);
    order
        .into_iter()
        .map(|it| dropdown.options[it].label.clone())
        .collect()
}

fn select(stage: &mut Stage, name: &str, index: usize) {
    let dropdown = stage.id(name);
    stage.send(SceneEvent::OptionSelected { dropdown, index });
}

#[test]
fn the_options_are_read_in_every_way_that_a_client_of_the_format_reads_them() {
    let stage = Stage::new(form(
        "immediate",
        vec![
            dropdown("typed", listed(sizes()), json!({})),
            // The Web SDK and Android take the list of an object that names no type.
            dropdown("untyped", json!({ "options": sizes() }), json!({})),
            // The Web SDK takes the list of every object that is not a preset.
            dropdown(
                "of_a_new_type",
                json!({ "type": "ranked", "options": sizes() }),
                json!({}),
            ),
            // Android takes a list or the name of a preset by itself.
            dropdown("list", sizes(), json!({})),
            dropdown(
                "preset",
                json!({ "type": "preset", "preset": "us_states" }),
                json!({}),
            ),
            dropdown("preset_name", json!("us_states"), json!({})),
        ],
    ));

    for name in ["typed", "untyped", "of_a_new_type", "list"] {
        assert_eq!(labels(&stage, name), ["Small", "Medium", "Large"], "{name}");
    }
    let states = labels(&stage, "preset");
    assert_eq!(states[0], "Alabama");
    assert_eq!(labels(&stage, "preset_name"), states);
}

/// The format reserves `selection_mode: multiple` and no SDK draws it. The Web SDK
/// does not read the key, so a dropdown takes one answer there, and here.
#[test]
fn a_dropdown_takes_one_answer_whatever_its_selection_mode() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![
            dropdown(
                "size",
                listed(sizes()),
                json!({ "selection_mode": "multiple" }),
            ),
            submit(),
        ],
    ));

    select(&mut stage, "size", 0);
    select(&mut stage, "size", 2);
    assert_eq!(stage.scene.selected_option(stage.id("size")), Some(2));

    stage.tap("send");
    stage.wait(1.0);
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"]["size"],
        json!({ "type": "single_choice", "value": "l" }),
    );
}

fn clear(stage: &mut Stage, name: &str) {
    let dropdown = stage.id(name);
    stage.send(SceneEvent::OptionCleared { dropdown });
}

/// What predicates read about the dropdown `size`.
fn size_in_state(stage: &Stage) -> Value {
    stage.state("size")["$forms"]["current"]["data"]["children"]["size"].clone()
}

fn sets_attributes(stage: &Stage) -> bool {
    let mut effects = stage.effects.iter();
    effects.any(|it| matches!(it, SceneEffect::SetAttributes(_)))
}

/// On the web the first entry of the list stands for no answer, and a dropdown
/// that is not required lets the user go back to it.
#[test]
fn going_back_to_the_first_entry_takes_the_answer_back() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![
            dropdown(
                "size",
                listed(sizes()),
                json!({
                    "place_holder": "Choose a size",
                    "attribute_name": { "channel": "size" },
                    "event_handlers": [{
                        "type": "form_input",
                        "state_actions": [{ "type": "set_form_value", "key": "chosen" }],
                    }],
                }),
            ),
            submit(),
        ],
    ));
    let size = stage.id("size");

    select(&mut stage, "size", 1);
    assert_eq!(stage.state("size")["chosen"], "m");

    clear(&mut stage, "size");
    assert_eq!(stage.scene.selected_option(size), None);
    assert_eq!(stage.state("size")["chosen"], "", "handlers hear of it");
    assert_eq!(
        size_in_state(&stage)["value"],
        "",
        "the web keeps an empty text as the value"
    );

    stage.tap("send");
    stage.wait(1.0);
    assert!(!sets_attributes(&stage), "no answer, no attribute");
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"]["size"],
        json!({ "type": "single_choice", "value": "" }),
    );
}

#[test]
fn a_required_dropdown_keeps_its_answer() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![
            dropdown("size", listed(sizes()), json!({ "required": true })),
            submit(),
        ],
    ));

    select(&mut stage, "size", 1);
    clear(&mut stage, "size");

    assert_eq!(stage.scene.selected_option(stage.id("size")), Some(1));
    stage.tap("send");
    stage.wait(1.0);
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"]["size"],
        json!({ "type": "single_choice", "value": "m" }),
    );
}

/// Nothing changes when the first entry is chosen while it already shows.
#[test]
fn a_dropdown_without_an_answer_has_nothing_to_take_back() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![
            dropdown(
                "size",
                listed(sizes()),
                json!({
                    "event_handlers": [{
                        "type": "form_input",
                        "state_actions": [{ "type": "set_form_value", "key": "chosen" }],
                    }],
                }),
            ),
            submit(),
        ],
    ));

    clear(&mut stage, "size");

    assert_eq!(stage.state("size")["chosen"], Value::Null);
    assert_eq!(size_in_state(&stage).get("value"), None);
    stage.tap("send");
    stage.wait(1.0);
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"],
        json!({}),
    );
}
