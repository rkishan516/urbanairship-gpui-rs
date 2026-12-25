//! Form status, submission and what a form hands over.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::model::{AttributeName, AttributeValue};
use airship_layout::scene::{AttributeChange, FieldStatus, FormStatus, SceneEffect, SceneEvent};
use serde_json::{Value, json};
use support::form::{checkbox, form, form_result, radio, score, submit, text, toggle};
use support::stage::{Stage, button, column, label, with_state};

#[test]
fn an_immediate_form_enables_submit_once_it_is_valid() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![text("name", "text", true), submit()],
    ));
    assert!(!stage.is_enabled("send"));
    stage.type_text("name", "  ");
    assert!(!stage.is_enabled("send"));
    stage.type_text("name", " Ada ");
    assert!(stage.is_enabled("send"));
    assert_eq!(
        stage.scene.form_status(stage.id("send")),
        Some(FormStatus::Valid)
    );
    stage.take();

    stage.tap("send");
    assert_eq!(
        stage.take_reports(),
        [
            json!(["in_app_button_tap", { "button_identifier": "send" }]),
            json!(["in_app_form_result", { "forms": { "survey": {
                "type": "form",
                "response_type": "user_feedback",
                "children": { "name": { "type": "text_input", "value": "Ada" } },
            } } }]),
        ]
    );
    assert!(!stage.is_enabled("name"), "a submitted form takes no input");
    stage.tap("send");
    assert_eq!(stage.take(), [], "and is handed in once");
}

#[test]
fn a_form_reports_its_display_once() {
    let mut stage = Stage::waiting(form("immediate", vec![submit()]));
    stage.send(SceneEvent::Displayed);
    assert_eq!(
        stage.take_reports(),
        [
            json!(["in_app_form_display", {
                "form_identifier": "survey",
                "form_type": "form",
                "form_response_type": "user_feedback",
            }]),
            json!(["in_app_display", {}]),
        ]
    );
    stage.wait(1.0);
    assert_eq!(stage.take(), []);
}

#[test]
fn an_on_demand_form_checks_when_the_button_asks() {
    let error = json!({ "state_actions": [{ "type": "set", "key": "error", "value": true }] });
    let edit = json!({ "state_actions": [{ "type": "set", "key": "error", "value": false }] });
    let mut input = text("name", "text", true);
    input["on_error"] = error;
    input["on_edit"] = edit;
    let next = button(
        "next",
        json!({ "button_click": ["form_validate"], "actions": { "went_on": true } }),
    );
    let mut stage = Stage::new(with_state(form("on_demand", vec![input, next, submit()])));
    assert!(stage.is_enabled("send"), "nothing is known to be wrong yet");
    assert_eq!(stage.state("name")["error"], Value::Null);

    stage.tap("next");
    assert_eq!(stage.state("name")["error"], json!(true));
    assert_eq!(
        stage.scene.field_status(stage.id("name")),
        Some(FieldStatus::Invalid)
    );
    assert!(stage.scene.shows_error(stage.id("name")));
    assert!(!stage.is_enabled("send"));
    assert_eq!(
        stage.take(),
        [SceneEffect::ClearFocus],
        "the tap ends at the validation"
    );

    stage.type_text("name", "Ada");
    assert_eq!(stage.state("name")["error"], json!(false));
    stage.tap("next");
    assert_eq!(stage.take_actions().len(), 1);
    stage.tap("send");
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"]["name"]["value"],
        "Ada"
    );
}

#[test]
fn every_kind_of_input_reports_its_own_type() {
    let mut secret = text("secret", "text", false);
    secret["redact_input"] = json!(true);
    let mut stage = Stage::new(form(
        "immediate",
        vec![
            json!({
                "type": "checkbox_controller", "identifier": "foods", "min_selection": 1,
                "max_selection": 2, "required": true,
                "view": column(vec![checkbox("fish"), checkbox("rice"), checkbox("beans")]),
            }),
            json!({
                "type": "radio_input_controller", "identifier": "color", "required": true,
                "attribute_name": { "channel": "favorite" },
                "view": column(vec![radio("red"), radio("blue")]),
            }),
            toggle("news", false),
            score("rating"),
            secret,
            text("empty", "text", false),
            json!({
                "type": "dropdown_input", "identifier": "size", "text_appearance": {},
                "options": { "type": "default", "options": [
                    { "reporting_value": "s", "label": "Small" },
                    { "reporting_value": "l", "label": "Large" },
                ] },
            }),
            submit(),
        ],
    ));
    stage.tap("fish");
    stage.tap("rice");
    assert!(!stage.is_enabled("beans"), "two are the most");
    assert!(stage.is_enabled("fish"));
    stage.tap("fish");
    stage.tap("beans");
    stage.tap("red");
    stage.tap("blue");
    assert!(!stage.scene.is_selected(stage.id("red")));
    stage.tap("news");
    let rating = stage.id("rating");
    stage.send(SceneEvent::ScoreSelected {
        input: rating,
        score: 11,
    });
    assert_eq!(stage.scene.score(rating), None, "out of range");
    stage.send(SceneEvent::ScoreSelected {
        input: rating,
        score: 9,
    });
    stage.type_text("secret", "hush");
    let size = stage.id("size");
    stage.send(SceneEvent::OptionSelected {
        dropdown: size,
        index: 1,
    });
    assert_eq!(stage.scene.selected_option(size), Some(1));
    stage.tap("send");
    assert!(
        stage
            .effects
            .contains(&SceneEffect::SetAttributes(vec![AttributeChange {
                name: AttributeName {
                    channel: Some("favorite".into()),
                    contact: None
                },
                value: AttributeValue::Text("blue".into()),
            }]))
    );
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"],
        json!({
            "foods": { "type": "multiple_choice", "value": ["rice", "beans"] },
            "color": { "type": "single_choice", "value": "blue" },
            "news": { "type": "toggle", "value": true },
            "rating": { "type": "score", "value": 9 },
            "secret": { "type": "text_input", "value": "REDACTED", "is_redacted": true },
            "size": { "type": "single_choice", "value": "l" },
        })
    );
}

#[test]
fn an_nps_form_names_its_score() {
    let mut stage = Stage::new(json!({
        "type": "nps_form_controller",
        "identifier": "nps",
        "nps_identifier": "rating",
        "response_type": "nps",
        "submit": "submit_event",
        "view": column(vec![
            json!({
                "type": "score_controller", "identifier": "rating", "required": true,
                "view": column((8..=10).map(|value| json!({
                    "type": "score_toggle_layout",
                    "identifier": format!("score {value}"),
                    "reporting_value": value,
                    "attribute_value": value,
                    "view": label(&value.to_string(), json!({})),
                })).collect()),
            }),
            submit(),
        ]),
    }));
    stage.tap("score 8");
    stage.tap("score 10");
    assert!(!stage.scene.is_selected(stage.id("score 8")));
    stage.tap("send");
    assert_eq!(
        form_result(&mut stage),
        json!({ "forms": { "nps": {
            "type": "nps",
            "response_type": "nps",
            "score_id": "rating",
            "children": { "rating": { "type": "score", "value": 10 } },
        } } })
    );
}

/// Web SDK 2.25.2 goes by `response_type` alone and not by the type of the view.
#[test]
fn a_result_says_user_feedback_unless_the_layout_says_nps() {
    let nps = json!({ "type": "nps_form_controller", "nps_identifier": "name" });
    let plain = json!({ "type": "form_controller" });
    let feedback = json!({
        "type": "form", "response_type": "user_feedback",
        "children": { "name": { "type": "text_input", "value": "Ada" } },
    });
    let cases = [
        (&plain, None, Some(&feedback)),
        (&plain, Some("feedback"), Some(&feedback)),
        (&nps, None, Some(&feedback)),
        (&nps, Some("feedback"), Some(&feedback)),
        (&plain, Some("nps"), None),
    ];
    for (view, response_type, expected) in cases {
        let mut layout = form("immediate", vec![text("name", "text", true), submit()]);
        for (key, value) in view.as_object().unwrap() {
            layout[key] = value.clone();
        }
        layout["response_type"] = json!(response_type);
        let mut stage = Stage::waiting(layout);
        stage.send(SceneEvent::Displayed);
        let display = &stage.take_reports()[0][1];
        assert_eq!(display["form_response_type"], json!(response_type));
        let form_type = if expected.is_some() { "form" } else { "nps" };
        assert_eq!(display["form_type"], form_type);

        stage.type_text("name", "Ada");
        stage.take();
        stage.tap("send");
        let reports = stage.take_reports();
        let result = reports.iter().find(|it| it[0] == "in_app_form_result");
        assert_eq!(
            result.map(|it| &it[1]["forms"]["survey"]),
            expected,
            "{view} {response_type:?}"
        );
        assert!(!stage.is_enabled("name"), "it is submitted all the same");
    }
}

#[test]
fn a_child_form_travels_inside_its_parent() {
    let child = json!({
        "type": "form_controller",
        "identifier": "child",
        "view": column(vec![
            text("street", "text", true),
            button("save", json!({ "button_click": ["form_submit"] })),
        ]),
    });
    let mut stage = Stage::new(form(
        "immediate",
        vec![text("name", "text", true), child, submit()],
    ));
    stage.type_text("name", "Ada");
    stage.type_text("street", "Main");
    stage.take();
    stage.tap("save");
    assert_eq!(
        stage.take_report_types(),
        ["in_app_button_tap"],
        "no result of its own"
    );
    assert!(!stage.is_enabled("street"));
    assert!(stage.is_enabled("name"));
    stage.tap("send");
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"],
        json!({
            "name": { "type": "text_input", "value": "Ada" },
            "child": {
                "type": "form",
                "response_type": "user_feedback",
                "children": { "street": { "type": "text_input", "value": "Main" } },
            },
        })
    );
}

#[test]
fn a_child_form_that_was_not_submitted_is_left_out() {
    let child = json!({
        "type": "form_controller", "identifier": "child",
        "view": text("street", "text", true),
    });
    let mut stage = Stage::new(form(
        "immediate",
        vec![text("name", "text", true), child, submit()],
    ));
    stage.type_text("name", "Ada");
    stage.type_text("street", "Main");
    stage.tap("send");
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"],
        json!({ "name": { "type": "text_input", "value": "Ada" } })
    );
}

#[test]
fn predicates_read_answers_and_status() {
    let answered = json!({
        "scope": ["$forms", "current", "data", "children", "name"],
        "key": "value",
        "value": { "equals": "Ada" },
    });
    let hint = label(
        "hello Ada",
        json!({ "visibility": { "default": false, "invert_when_state_matches": answered } }),
    );
    let mut stage = Stage::new(form("immediate", vec![text("name", "text", true), hint]));
    assert_eq!(
        stage.state("name")["$forms"]["current"],
        json!({
            "data": {
                "type": "form",
                "children": { "name": {
                    "type": "text_input", "value": "", "status": { "type": "invalid" }
                } },
            },
            "status": { "type": "invalid" },
        })
    );
    stage.type_text("name", "Ada");
    assert!(stage.is_visible("hello Ada"));
    assert_eq!(
        stage.state("name")["$forms"]["current"]["data"]["children"]["name"],
        json!({
            "type": "text_input",
            "value": "Ada",
            "status": { "type": "valid", "result": { "type": "text_input", "value": "Ada" } },
        })
    );
}

#[test]
fn an_input_can_store_its_value_in_the_state() {
    let mut input = toggle("news", false);
    input["event_handlers"] = json!([{
        "type": "form_input",
        "state_actions": [{ "type": "set_form_value", "key": "wants_news" }],
    }]);
    let mut stage = Stage::new(with_state(form("immediate", vec![input])));
    stage.tap("news");
    assert_eq!(stage.state("news")["wants_news"], json!(true));
}

#[test]
fn a_toggle_layout_runs_its_outcomes_also_when_another_option_wins() {
    let option = |name: &str| {
        let set = |value: Value| json!({ "state_actions": [{ "type": "set", "key": name, "value": value }] });
        json!({
            "type": "radio_input_toggle_layout", "identifier": name, "reporting_value": name,
            "on_toggle_on": set(json!("on")), "on_toggle_off": set(json!("off")),
            "view": label(&format!("{name} label"), json!({})),
        })
    };
    let mut stage = Stage::new(with_state(form(
        "immediate",
        vec![json!({
            "type": "radio_input_controller", "identifier": "plan",
            "view": column(vec![option("basic"), option("pro")]),
        })],
    )));
    assert_eq!(stage.state("basic")["basic"], Value::Null);
    stage.tap("basic");
    stage.tap("pro");
    assert_eq!(stage.state("basic")["basic"], json!("off"));
    assert_eq!(stage.state("basic")["pro"], json!("on"));
}

#[test]
fn a_submitted_form_closes_its_views_and_shows_in_the_state() {
    // `form_submission` closes a view once the form is handed in.
    let mut stage = Stage::new(form(
        "immediate",
        vec![
            text("name", "text", true),
            submit(),
            button("edit", json!({ "enabled": ["form_submission"] })),
            label(
                "thanks",
                json!({ "visibility": { "default": false, "invert_when_state_matches": {
                    "scope": ["$forms", "current", "status"], "key": "type",
                    "value": { "equals": "submitted" },
                } } }),
            ),
        ],
    ));
    stage.type_text("name", "Ada");
    assert!(stage.is_enabled("edit"));
    assert!(!stage.is_visible("thanks"));
    stage.tap("send");
    assert!(!stage.is_enabled("edit"));
    assert!(stage.is_visible("thanks"));
}

#[test]
fn a_form_of_optional_fields_can_be_handed_in_empty() {
    let done = button(
        "done",
        json!({ "button_click": ["form_submit", "dismiss"], "enabled": ["form_validation"] }),
    );
    let mut stage = Stage::new(form(
        "immediate",
        vec![text("comment", "text", false), done],
    ));
    assert!(stage.is_enabled("done"));
    stage.tap("done");
    assert_eq!(
        stage.take_report_types(),
        [
            "in_app_button_tap",
            "in_app_form_result",
            "in_app_resolution"
        ]
    );
}

#[test]
fn an_answer_wins_over_an_untouched_input_of_the_same_name() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![text("q", "text", true), toggle("q", false), submit()],
    ));
    stage.type_text("q", "hello");
    let data = &stage.state("q")["$forms"]["current"]["data"];
    assert_eq!(data["children"]["q"]["value"], "hello");
    stage.tap("send");
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"]["q"],
        json!({ "type": "text_input", "value": "hello" })
    );
}

#[test]
fn an_input_that_nobody_touched_is_not_called_wrong() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![text("name", "text", true), submit()],
    ));
    let name = stage.id("name");
    assert_eq!(stage.scene.field_status(name), Some(FieldStatus::Invalid));
    assert!(!stage.scene.shows_error(name));
    stage.type_text("name", "Ada");
    stage.type_text("name", "");
    assert!(stage.scene.shows_error(name));
}

/// A survey on three pages that follow each other, with buttons to its ends.
fn survey_on_pages() -> Stage {
    let field = |it: &str| json!({ "identifier": it, "view": text(it, "text", false) });
    let pages = ["one", "two", "three"].map(field);
    let mut views = vec![json!({ "type": "pager", "items": pages })];
    views.push(button("next", json!({ "button_click": ["pager_next"] })));
    for end in ["start", "end"] {
        let jump = json!({ "type": "pager_jump_navigation", "page": end });
        views.push(button(end, json!({ "outcomes": [jump] })));
    }
    let pager = json!({
        "type": "pager_controller", "identifier": "tour", "view": column(views),
    });
    Stage::new(form("on_demand", vec![pager, submit()]))
}

fn sent_answers(stage: &mut Stage) -> Vec<String> {
    stage.take();
    stage.tap("send");
    let result = form_result(stage);
    let answers = result["forms"]["survey"]["children"].as_object().unwrap();
    answers.keys().cloned().collect()
}

#[test]
fn answers_count_up_to_the_page_that_the_user_is_on() {
    let mut stage = survey_on_pages();
    for page in ["one", "two", "three"] {
        stage.type_text(page, page);
        stage.tap("next");
    }
    stage.tap("start");
    stage.tap("end");
    assert_eq!(sent_answers(&mut stage), ["one", "two", "three"]);

    let mut stage = survey_on_pages();
    stage.type_text("one", "one");
    stage.tap("next");
    stage.type_text("two", "two");
    stage.tap("start");
    assert_eq!(sent_answers(&mut stage), ["one"]);
}
