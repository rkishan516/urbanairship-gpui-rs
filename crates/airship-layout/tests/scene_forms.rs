//! Form status, submission and what a form hands over.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::model::{AttributeName, AttributeValue};
use airship_layout::scene::{AttributeChange, FieldStatus, FormStatus, SceneEffect, SceneEvent};
use serde_json::{Value, json};
use support::form::{checkbox, form, form_result, radio, score, submit, text, toggle};
use support::stage::{Stage, button, column, label, with_state};

fn status(stage: &Stage) -> FormStatus {
    stage.scene.form_status(stage.id("send")).unwrap()
}

#[test]
fn the_first_page_is_reported_before_the_form_around_it_is_known() {
    let pages = json!({
        "type": "pager_controller",
        "identifier": "tour",
        "view": { "type": "pager", "items": [
            { "identifier": "one", "view": label("One", json!({})) },
            { "identifier": "two", "view": label("Two", json!({})) },
        ] },
    });
    let mut stage = Stage::waiting(form("on_demand", vec![pages, toggle("news", false)]));
    stage.send(SceneEvent::Displayed);
    let reports: Vec<_> = stage
        .take()
        .into_iter()
        .filter_map(|it| match it {
            SceneEffect::Report { report, context } => {
                Some((report.event_type(), context.form.is_some()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        reports,
        [
            ("in_app_page_view", false),
            ("in_app_form_display", true),
            ("in_app_display", true),
        ]
    );
}

#[test]
fn a_tap_that_needs_the_form_is_reported_without_its_metadata() {
    let with_metadata = |name: &str, clicks: Value| {
        button(
            name,
            json!({ "button_click": clicks, "reporting_metadata": { "place": "footer" } }),
        )
    };
    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            text("name", "text", false),
            with_metadata("plain", json!([])),
            with_metadata("check", json!(["form_validate"])),
            with_metadata("send", json!(["form_submit"])),
        ],
    ));
    let mut metadata_of = |name: &str| {
        stage.tap_and_validate(name);
        let reports = stage.take_reports();
        let tap = reports.iter().find(|it| it[0] == "in_app_button_tap");
        tap.unwrap()[1].get("reporting_metadata").cloned()
    };
    assert_eq!(metadata_of("plain"), Some(json!({ "place": "footer" })));
    assert_eq!(metadata_of("check"), None);
    assert_eq!(metadata_of("send"), None);
}

#[test]
fn an_immediate_form_enables_submit_once_it_is_answered() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![text("name", "text", true), submit()],
    ));
    assert!(!stage.is_enabled("send"));
    stage.type_text("name", "Ada");
    stage.type_text("name", "");
    assert!(!stage.is_enabled("send"));
    stage.type_text("name", " Ada ");
    assert!(stage.is_enabled("send"));
    assert_eq!(status(&stage), FormStatus::Validating);
    stage.wait(0.99);
    assert_eq!(status(&stage), FormStatus::Validating);
    stage.wait(0.01);
    assert_eq!(status(&stage), FormStatus::Valid);
    stage.take();

    stage.tap("send");
    assert_eq!(
        stage.take_reports(),
        [
            json!(["in_app_form_result", { "forms": { "survey": {
                "type": "form",
                "response_type": "user_feedback",
                "children": { "name": { "type": "text_input", "value": " Ada " } },
            } } }]),
            json!(["in_app_button_tap", { "button_identifier": "send" }]),
        ]
    );
    assert!(!stage.is_enabled("name"), "a submitted form takes no input");
    stage.tap_and_validate("send");
    assert_eq!(stage.take(), [], "and is handed in once");
}

#[test]
fn a_form_reports_its_display_once() {
    let mut stage = Stage::waiting(form("immediate", vec![text("name", "text", false)]));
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
    assert_eq!(stage.state("name")["error"], Value::Null);
    stage.wait(1.0);
    assert_eq!(stage.state("name")["error"], json!(true));
    assert_eq!(
        stage.scene.field_status(stage.id("name")),
        Some(FieldStatus::Pending),
        "nobody has answered it yet"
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
    stage.tap_and_validate("next");
    assert_eq!(stage.take_actions().len(), 1);
    stage.tap_and_validate("send");
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"]["name"]["value"],
        "Ada"
    );
}

/// Played on Web SDK 2.25.2 with text fields, radio buttons and checkboxes.
#[test]
fn a_validation_signal_runs_its_outcomes_and_state_actions_only() {
    let send = json!({ "ran": true });
    let signals = [
        (
            json!({ "outcomes": [{ "type": "airship_action", "actions": send }] }),
            1,
        ),
        (json!({ "actions": send }), 0),
        (json!({ "behaviors": ["dismiss"] }), 0),
    ];
    for (signal, actions) in signals {
        let mut input = text("name", "text", false);
        input["on_edit"] = signal.clone();
        let mut stage = Stage::new(form("on_demand", vec![input]));
        stage.type_text("name", "Ada");
        let ran = stage.take();
        let is_action = |it: &&SceneEffect| matches!(it, SceneEffect::RunActions { .. });
        assert_eq!(ran.iter().filter(is_action).count(), actions, "{signal}");
        assert!(
            !ran.iter()
                .any(|it| matches!(it, SceneEffect::Dismiss { .. })),
            "{signal}"
        );
    }
}

/// The limits as `min_selection` and `max_selection`. Played on Web SDK 2.25.2.
#[test]
fn every_choice_is_taken_and_reported_whatever_the_maximum() {
    for mode in ["on_demand", "immediate"] {
        for limits in [(None, Some(0)), (Some(1), Some(2)), (Some(3), Some(1))] {
            let options = ["fish", "rice", "beans"];
            let mut stage = Stage::new(form(
                mode,
                vec![
                    json!({
                        "type": "checkbox_controller", "identifier": "foods", "required": true,
                        "min_selection": limits.0, "max_selection": limits.1,
                        "view": column(options.map(checkbox).to_vec()),
                    }),
                    submit(),
                ],
            ));
            for option in options {
                assert!(
                    stage.scene.is_enabled(stage.id(option)),
                    "{mode} {limits:?}"
                );
                stage.tap(option);
            }
            stage.tap_and_validate("send");
            assert_eq!(
                form_result(&mut stage)["forms"]["survey"]["children"]["foods"]["value"],
                json!(options),
                "{mode} {limits:?}"
            );
        }
    }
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
    stage.tap("fish");
    stage.tap("beans");
    stage.tap("red");
    stage.tap("blue");
    assert!(!stage.scene.is_selected(stage.id("red")));
    stage.tap("news");
    let rating = stage.id("rating");
    stage.send(SceneEvent::ScoreSelected {
        input: rating,
        score: 11.,
    });
    assert_eq!(stage.scene.score(rating), None, "out of range");
    stage.send(SceneEvent::ScoreSelected {
        input: rating,
        score: 9.,
    });
    stage.type_text("secret", "hush");
    let size = stage.id("size");
    stage.send(SceneEvent::OptionSelected {
        dropdown: size,
        index: 1,
    });
    assert_eq!(stage.scene.selected_option(size), Some(1));
    stage.tap_and_validate("send");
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
            "empty": { "type": "text_input", "value": "" },
            "size": { "type": "single_choice", "value": "l" },
        })
    );
}

#[test]
fn a_score_can_be_chosen_among_layouts() {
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
    stage.tap_and_validate("send");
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
        stage.tap_and_validate("send");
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
    stage.tap_and_validate("save");
    assert_eq!(
        stage.take_report_types(),
        ["in_app_button_tap"],
        "no result of its own"
    );
    assert!(!stage.is_enabled("street"));
    assert!(stage.is_enabled("name"));
    stage.tap_and_validate("send");
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"],
        json!({
            "name": { "type": "text_input", "value": "Ada" },
            "child": {
                "type": "form",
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
    stage.tap_and_validate("send");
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
                "children": { "name": {
                    "type": "text_input", "value": "", "status": { "type": "pending_validation" }
                } },
            },
            "status": { "type": "pending_validation" },
        })
    );
    stage.type_text("name", "Ada");
    assert!(stage.is_visible("hello Ada"));
    for status in ["validating", "valid"] {
        assert_eq!(
            stage.state("name")["$forms"]["current"]["data"]["children"]["name"],
            json!({ "type": "text_input", "value": "Ada", "status": { "type": status } })
        );
        stage.wait(1.0);
    }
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
    stage.tap_and_validate("send");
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
    stage.tap_and_validate("done");
    assert_eq!(
        stage.take_report_types(),
        [
            "in_app_form_result",
            "in_app_button_tap",
            "in_app_resolution"
        ]
    );
}

/// What Web SDK 2.25.2 sends for a form that nobody filled in.
#[test]
fn inputs_that_nobody_touched_are_reported_where_the_web_sdk_does() {
    let mut secret = text("secret", "text", false);
    secret["redact_input"] = true.into();
    let mut rate = score("rate");
    rate["required"] = false.into();
    let boxes = json!({
        "type": "checkbox_controller", "identifier": "boxes", "required": false,
        "view": checkbox("one"),
    });
    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            text("note", "text", false),
            text("amount", "number", false),
            text("letter", "text_multiline", false),
            text("mail", "email", false),
            rate,
            toggle("news", false),
            secret,
            boxes,
            submit(),
        ],
    ));
    stage.take();
    stage.tap_and_validate("send");
    let empty = json!({ "type": "text_input", "value": "" });
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"],
        json!({
            "note": empty,
            "amount": empty,
            "letter": empty,
            "news": { "type": "toggle", "value": false },
            "secret": { "type": "text_input", "value": "REDACTED", "is_redacted": true },
            "boxes": { "type": "multiple_choice", "value": [] },
        })
    );
}

/// As on web, where spaces are an answer.
#[test]
fn a_text_goes_out_as_it_was_typed() {
    let mut note = text("note", "text", true);
    note["attribute_name"] = json!({ "channel": "note" });
    let mut stage = Stage::new(form("immediate", vec![note, submit()]));
    assert!(!stage.is_enabled("send"));
    stage.type_text("note", "  ");
    assert!(stage.is_enabled("send"));
    stage.take();
    stage.tap_and_validate("send");
    let sent = stage.take();
    let note = sent.iter().find_map(|it| match it {
        SceneEffect::SetAttributes(changes) => Some(changes[0].value.clone()),
        _ => None,
    });
    assert_eq!(note, Some(AttributeValue::Text("  ".into())));
}

#[test]
fn a_form_that_does_not_say_submit_reports_like_any_other() {
    let mut layout = form("immediate", vec![text("name", "text", true), submit()]);
    layout.as_object_mut().unwrap().remove("submit");
    let mut stage = Stage::waiting(layout);
    stage.send(SceneEvent::Displayed);
    assert_eq!(
        stage.take_report_types(),
        ["in_app_form_display", "in_app_display"]
    );
    stage.type_text("name", "Ada");
    stage.take();
    stage.tap_and_validate("send");
    assert_eq!(
        stage.take_report_types(),
        ["in_app_form_result", "in_app_button_tap"]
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
    stage.tap_and_validate("send");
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
    assert_eq!(stage.scene.field_status(name), Some(FieldStatus::Pending));
    assert!(!stage.scene.shows_error(name));
    stage.type_text("name", "Ada");
    stage.type_text("name", "");
    stage.wait(1.0);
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
    stage.tap_and_validate("send");
    let result = form_result(stage);
    let answers = result["forms"]["survey"]["children"].as_object().unwrap();
    answers.keys().cloned().collect()
}

#[test]
fn answers_count_up_to_the_page_that_the_user_is_on() {
    let mut stage = survey_on_pages();
    for page in ["one", "two", "three"] {
        stage.type_text(page, page);
        stage.tap_and_validate("next");
    }
    stage.tap("start");
    stage.tap("end");
    assert_eq!(sent_answers(&mut stage), ["one", "two", "three"]);

    let mut stage = survey_on_pages();
    stage.type_text("one", "one");
    stage.tap_and_validate("next");
    stage.type_text("two", "two");
    stage.tap("start");
    assert_eq!(sent_answers(&mut stage), ["one"]);
}

/// Measured with Web SDK 2.25.2: 1.0 s after the press, and a text has to be
/// left alone for a second before that.
#[test]
fn a_form_is_validated_for_a_second_before_it_is_handed_in() {
    // Seconds between the edit and the press, and then until the result.
    for (pause, expected) in [(0.05, 1.95), (0.3, 1.7), (0.6, 1.4), (0.9, 1.1), (1.2, 1.0)] {
        let mut stage = Stage::new(form(
            "on_demand",
            vec![text("name", "text", true), submit()],
        ));
        stage.type_text("name", "Ada");
        stage.wait(pause);
        stage.take();
        stage.tap("send");
        stage.wait(expected - 0.001);
        assert!(stage.take_reports().is_empty(), "{pause}");
        assert!(stage.is_enabled("name"), "the text can still be changed");
        stage.wait(0.002);
        assert_eq!(
            stage.take_report_types(),
            ["in_app_form_result", "in_app_button_tap"],
            "{pause}"
        );
    }
}

#[test]
fn a_choice_is_not_validated_until_a_button_asks() {
    for mode in ["immediate", "on_demand"] {
        let mut stage = Stage::new(form(mode, vec![toggle("news", true), submit()]));
        let news = stage.id("news");
        stage.send(SceneEvent::Tapped(news));
        stage.wait(5.0);
        assert_eq!(status(&stage), FormStatus::PendingValidation, "{mode}");
        assert!(stage.is_enabled("send"), "{mode}");
        stage.take();
        stage.tap("send");
        stage.wait(0.999);
        assert!(stage.take_reports().is_empty(), "{mode}");
        stage.wait(0.002);
        assert_eq!(
            stage.take_report_types(),
            ["in_app_form_result", "in_app_button_tap"],
            "{mode}"
        );
    }
}

/// A button without `enabled` can be pressed all the time.
fn plain(identifier: &str, clicks: Value) -> Value {
    button(identifier, json!({ "button_click": clicks }))
}

#[test]
fn a_form_that_is_wrong_ignores_its_buttons_until_an_input_changes() {
    let views = vec![
        text("name", "text", true),
        plain("send", json!(["form_submit"])),
    ];
    let mut stage = Stage::new(form("on_demand", views));
    stage.take();
    for _ in 0..2 {
        stage.tap_and_validate("send");
        assert_eq!(status(&stage), FormStatus::Invalid);
        assert!(stage.take_reports().is_empty());
    }
    stage.type_text("name", "Ada");
    assert_eq!(status(&stage), FormStatus::PendingValidation);
    stage.take();
    stage.tap_and_validate("send");
    assert_eq!(status(&stage), FormStatus::Submitted);
}

#[test]
fn buttons_that_wait_for_one_validation_end_together() {
    for order in [["send", "check"], ["check", "send"]] {
        let mut stage = Stage::new(form(
            "on_demand",
            vec![
                toggle("news", false),
                plain("check", json!(["form_validate"])),
                plain("send", json!(["form_submit"])),
            ],
        ));
        stage.take();
        stage.tap(order[0]);
        stage.wait(0.4);
        stage.tap(order[1]);
        stage.tap(order[0]);
        stage.wait(0.599);
        assert!(stage.take_reports().is_empty(), "{order:?}");
        stage.wait(0.002);
        let reports = stage.take_reports();
        let names: Vec<_> = reports
            .iter()
            .map(|it| it[1]["button_identifier"].as_str().unwrap_or("result"))
            .collect();
        assert_eq!(names, ["result", order[0], order[1]]);
    }
}

#[test]
fn a_change_during_the_validation_takes_the_press_back() {
    let views = vec![
        text("name", "text", true),
        plain("send", json!(["form_submit"])),
    ];
    let mut stage = Stage::new(form("on_demand", views));
    stage.type_text("name", "Ada");
    stage.tap("send");
    stage.wait(0.5);
    stage.type_text("name", "Bob");
    stage.take();
    stage.wait(5.0);
    assert!(stage.take_reports().is_empty());
    assert_ne!(status(&stage), FormStatus::Submitted);
}

#[test]
fn a_press_that_was_taken_back_does_not_go_with_the_next_validation() {
    for mode in ["on_demand", "immediate"] {
        let mut stage = Stage::new(form(
            mode,
            vec![
                toggle("news", false),
                plain("send", json!(["form_submit"])),
                plain("check", json!(["form_validate"])),
            ],
        ));
        stage.tap("send");
        stage.wait(0.4);
        stage.tap("news");
        stage.take();
        stage.tap_and_validate("check");
        assert_eq!(status(&stage), FormStatus::Valid, "{mode}");
        let types = stage.take_report_types();
        assert!(!types.iter().any(|it| it == "in_app_form_result"), "{mode}");
    }
}

#[test]
fn a_scene_that_closes_during_the_validation_hands_in_nothing() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            toggle("news", false),
            submit(),
            plain("no", json!(["dismiss"])),
        ],
    ));
    stage.take();
    stage.tap("send");
    stage.wait(0.3);
    stage.tap("no");
    stage.wait(5.0);
    assert_eq!(
        stage.take_report_types(),
        ["in_app_button_tap", "in_app_resolution"]
    );
}

#[test]
fn a_button_that_needs_a_valid_form_follows_its_mode() {
    let stage = |mode: &str| Stage::new(form(mode, vec![text("name", "text", true), submit()]));

    let mut immediate = stage("immediate");
    assert!(!immediate.is_enabled("send"), "a required text is missing");
    immediate.type_text("name", "Ada");
    assert!(immediate.is_enabled("send"), "while it is validated");
    immediate.type_text("name", "");
    assert!(!immediate.is_enabled("send"));

    let mut on_demand = stage("on_demand");
    assert!(on_demand.is_enabled("send"), "nobody has checked it");
    on_demand.tap("send");
    assert!(!on_demand.is_enabled("send"), "while it is validated");
    on_demand.wait(1.0);
    assert!(!on_demand.is_enabled("send"), "it is wrong");
    on_demand.type_text("name", "Ada");
    assert!(on_demand.is_enabled("send"));
}
