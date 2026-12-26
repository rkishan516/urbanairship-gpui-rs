//! When an answer and a form are called right or wrong, and what runs then. The
//! rules are those that the Web SDK 2.25.2 was seen to follow.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::model::AttributeValue;
use airship_layout::report::Resolution;
use airship_layout::scene::{FieldStatus, FormStatus, InputVerdict, SceneEffect, SceneEvent};
use serde_json::{Value, json};
use std::time::Duration;
use support::form::{
    MODES, answers, check, checkbox, form, form_result, form_status, radio, ran, save, score, sms,
    submit, text, toggle, tour, traced, with,
};
use support::stage::{Stage, button, column, label, setter, with_state};

fn choices(identifier: &str, required: bool, options: &[&str]) -> Value {
    json!({
        "type": "checkbox_controller", "identifier": identifier, "required": required,
        "view": column(options.iter().map(|it| checkbox(it)).collect()),
    })
}

fn choice(identifier: &str, required: bool, options: &[&str]) -> Value {
    json!({
        "type": "radio_input_controller", "identifier": identifier, "required": required,
        "view": column(options.iter().map(|it| radio(it)).collect()),
    })
}

fn dropdown(identifier: &str, required: bool) -> Value {
    json!({
        "type": "dropdown_input", "identifier": identifier, "required": required,
        "text_appearance": { "font_size": 14 },
        "options": { "type": "default", "options": [
            { "reporting_value": "s", "label": "Small" },
            { "reporting_value": "l", "label": "Large" },
        ] },
    })
}

fn toggle_layout(identifier: &str, required: bool) -> Value {
    json!({
        "type": "basic_toggle_layout", "identifier": identifier, "required": required,
        "view": label(&format!("{identifier} label"), json!({})),
    })
}

/// What Airship is told since the last look, and whether the context calls the
/// form handed in. A tap goes by the name of its button.
fn told(stage: &mut Stage) -> Vec<(String, bool)> {
    let reports = stage.take().into_iter().filter_map(|it| match it {
        SceneEffect::Report { report, context } => Some((report, context.form)),
        _ => None,
    });
    reports
        .map(|(report, form)| {
            let body = report.body();
            let button = body["button_identifier"].as_str();
            let name = button.unwrap_or(report.event_type()).to_owned();
            (name, form.is_some_and(|it| it.is_submitted))
        })
        .collect()
}

fn field_status(stage: &Stage, name: &str) -> FieldStatus {
    stage.scene.field_status(stage.id(name)).unwrap()
}

fn choose_score(stage: &mut Stage, name: &str, score: impl Into<f64>) {
    let input = stage.id(name);
    let score = score.into();
    stage.send(SceneEvent::ScoreSelected { input, score });
}

fn choose_option(stage: &mut Stage, name: &str, index: usize) {
    let dropdown = stage.id(name);
    stage.send(SceneEvent::OptionSelected { dropdown, index });
}

/// One input of every kind.
fn one_of_each(required: bool) -> Vec<Value> {
    vec![
        toggle("toggle", required),
        toggle_layout("layout", required),
        choices("choices", required, &["fish", "rice"]),
        choice("choice", required, &["red", "blue"]),
        with(score("score"), json!({ "required": required })),
        dropdown("dropdown", required),
        text("text", "text", required),
        text("number", "number", required),
        text("email", "email", required),
        sms(required),
    ]
}

#[test]
fn an_untouched_input_is_only_called_right_when_it_may_stay_as_it_is() {
    let waits = |kind: &str| json!({ "type": kind, "status": { "type": "pending_validation" } });
    let is = |kind: &str, value: Value, status: &str| json!({ "type": kind, "value": value, "status": { "type": status } });
    for mode in MODES {
        for (required, status) in [(true, "pending_validation"), (false, "valid")] {
            let stage = Stage::new(form(mode, one_of_each(required)));
            assert_eq!(
                Value::Object(answers(&stage, "text")),
                json!({
                    "toggle": is("toggle", json!(false), status),
                    "layout": is("toggle", json!(false), status),
                    "choices": is("multiple_choice", json!([]), status),
                    "choice": waits("single_choice"),
                    "score": waits("score"),
                    "dropdown": waits("single_choice"),
                    "text": is("text_input", json!(""), status),
                    "number": is("text_input", json!(""), status),
                    "email": is("email_input", json!(""), status),
                    "phone": waits("sms_input"),
                }),
                "{mode}, required: {required}"
            );
            assert_eq!(form_status(&stage, "text"), FormStatus::PendingValidation);
        }
    }
}

#[test]
fn an_untouched_group_that_asks_for_two_is_wrong_unless_it_is_required() {
    for (required, status) in [(false, FieldStatus::Invalid), (true, FieldStatus::Pending)] {
        let group = with(
            choices("foods", required, &["fish", "rice"]),
            json!({ "min_selection": 2 }),
        );
        let stage = Stage::new(form("on_demand", vec![group]));
        assert_eq!(field_status(&stage, "fish"), status);
    }
}

#[test]
fn a_dropdown_that_starts_with_an_answer_is_answered() {
    let size = with(dropdown("size", true), json!({ "default_value": "l" }));
    let mut stage = Stage::new(form("on_demand", vec![size, save()]));
    assert_eq!(field_status(&stage, "size"), FieldStatus::Valid);
    stage.tap("save");
    stage.wait(1.0);
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"],
        json!({ "size": { "type": "single_choice", "value": "l" } })
    );
}

#[test]
fn a_text_is_judged_one_second_after_the_last_key() {
    for mode in MODES {
        let views = vec![text("name", "text", true), text("note", "text", false)];
        let mut stage = Stage::new(form(mode, views));
        stage.type_text("name", "A");
        assert_eq!(field_status(&stage, "name"), FieldStatus::Validating);
        stage.wait(0.9);
        stage.type_text("name", "Ada");
        stage.wait(0.9);
        assert_eq!(
            answers(&stage, "name")["name"],
            json!({ "type": "text_input", "value": "Ada", "status": { "type": "validating" } })
        );
        stage.wait(0.1);
        assert_eq!(
            answers(&stage, "name")["name"],
            json!({ "type": "text_input", "value": "Ada", "status": { "type": "valid" } })
        );

        stage.type_text("name", "");
        assert_eq!(field_status(&stage, "name"), FieldStatus::Invalid);
        stage.type_text("note", "a");
        stage.type_text("note", "");
        assert_eq!(field_status(&stage, "note"), FieldStatus::Valid);
    }
}

#[test]
fn a_choice_is_judged_at_once_and_leaves_the_form_unvalidated() {
    for mode in MODES {
        let group = with(
            choices("foods", true, &["fish", "rice"]),
            json!({ "min_selection": 2 }),
        );
        let mut stage = Stage::new(form(mode, vec![toggle("news", true), group]));
        stage.tap("news");
        assert_eq!(field_status(&stage, "news"), FieldStatus::Valid);
        stage.tap("news");
        assert_eq!(field_status(&stage, "news"), FieldStatus::Invalid);
        stage.tap("fish");
        assert_eq!(field_status(&stage, "fish"), FieldStatus::Invalid);
        stage.tap("rice");
        assert_eq!(field_status(&stage, "fish"), FieldStatus::Valid);
        stage.wait(5.0);
        assert_eq!(form_status(&stage, "news"), FormStatus::PendingValidation);
        assert_eq!(stage.scene.next_deadline(), None);
    }
}

#[test]
fn an_immediate_form_validates_itself_while_the_user_types() {
    let mut stage = Stage::new(form("immediate", vec![text("name", "text", true)]));
    for (typed, verdict) in [("Ada", FormStatus::Valid), ("", FormStatus::Invalid)] {
        stage.type_text("name", typed);
        assert_eq!(form_status(&stage, "name"), FormStatus::Validating);
        stage.wait(0.9);
        assert_eq!(form_status(&stage, "name"), FormStatus::Validating);
        stage.wait(0.1);
        assert_eq!(form_status(&stage, "name"), verdict);
    }
}

#[test]
fn an_on_demand_form_waits_to_be_asked() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![text("name", "text", true), check(), save()],
    ));
    stage.type_text("name", "Ada");
    stage.wait(5.0);
    assert_eq!(form_status(&stage, "name"), FormStatus::PendingValidation);

    stage.tap("check");
    assert_eq!(form_status(&stage, "name"), FormStatus::Validating);
    stage.wait(0.9);
    assert_eq!(form_status(&stage, "name"), FormStatus::Validating);
    assert_eq!(stage.take_reports(), Vec::<Value>::new());
    stage.wait(0.1);
    assert_eq!(form_status(&stage, "name"), FormStatus::Valid);
    assert_eq!(stage.take_report_types(), ["in_app_button_tap"]);

    stage.tap("save");
    assert_eq!(
        stage.take_report_types(),
        ["in_app_form_result", "in_app_button_tap"],
        "a form that is known to be right goes out at once"
    );
}

#[test]
fn a_button_waits_for_a_text_that_is_still_being_checked() {
    for (mode, seconds) in [("on_demand", 2.0), ("immediate", 1.0)] {
        let mut stage = Stage::new(form(mode, vec![text("name", "text", true), save()]));
        stage.type_text("name", "Ada");
        stage.tap("save");
        assert!(stage.is_enabled("name"), "the user may go on typing");
        assert!(stage.is_enabled("save"));
        stage.wait(seconds - 0.1);
        assert_eq!(stage.take_reports(), Vec::<Value>::new(), "{mode}");
        stage.wait(0.1);
        assert_eq!(
            stage.take_report_types(),
            ["in_app_form_result", "in_app_button_tap"],
            "{mode}"
        );
        assert!(!stage.is_enabled("name"), "the answers are gone");
    }
}

/// One long tick has to end like many short ones.
#[test]
fn a_host_that_oversleeps_comes_to_the_same_result() {
    for mode in MODES {
        let mut stage = Stage::new(form(mode, vec![text("name", "text", true), save()]));
        stage.type_text("name", "Ada");
        stage.tap("save");
        stage.wait(60.0);
        assert_eq!(
            form_result(&mut stage)["forms"]["survey"]["children"]["name"]["value"],
            "Ada",
            "{mode}"
        );
        assert_eq!(stage.scene.next_deadline(), None);
    }
}

#[test]
fn an_answer_that_changes_takes_the_tap_back() {
    let mut stage = Stage::new(form("on_demand", vec![text("name", "text", true), save()]));
    stage.type_text("name", "Ada");
    stage.wait(1.0);
    stage.tap("save");
    stage.type_text("name", "Ada L");
    assert_eq!(form_status(&stage, "name"), FormStatus::PendingValidation);
    stage.wait(5.0);
    assert_eq!(stage.take_reports(), Vec::<Value>::new());

    for mode in MODES {
        let views = vec![text("name", "text", false), toggle("news", false), save()];
        let mut stage = Stage::new(form(mode, views));
        stage.tap("save");
        stage.tap("news");
        stage.wait(5.0);
        assert_eq!(stage.take_reports(), Vec::<Value>::new(), "{mode}");
        assert_eq!(form_status(&stage, "name"), FormStatus::PendingValidation);
    }
}

#[test]
fn an_immediate_form_hands_in_what_was_typed_after_the_tap() {
    let mut stage = Stage::new(form("immediate", vec![text("name", "text", true), save()]));
    stage.type_text("name", "Ada");
    stage.wait(0.5);
    stage.tap("save");
    stage.type_text("name", "Ada L");
    stage.wait(0.9);
    assert_eq!(stage.take_reports(), Vec::<Value>::new());
    stage.wait(0.1);
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"]["name"]["value"],
        "Ada L"
    );
}

/// The answers go first, whichever button hands them in.
#[test]
fn every_button_that_waits_goes_on_and_a_form_goes_out_once() {
    let hand = button("hand", json!({ "button_click": ["form_submit"] }));
    for (first, second) in [("check", "save"), ("save", "check"), ("save", "hand")] {
        let mut stage = Stage::new(form(
            "on_demand",
            vec![text("name", "text", false), check(), save(), hand.clone()],
        ));
        stage.tap(first);
        stage.wait(0.5);
        stage.tap(second);
        stage.wait(0.5);
        let handed_in = |name: &str| (name.to_owned(), true);
        assert_eq!(
            told(&mut stage),
            ["in_app_form_result", first, second].map(handed_in)
        );
    }

    let mut stage = Stage::new(form("on_demand", vec![text("name", "text", false), save()]));
    stage.tap("save");
    stage.tap("save");
    stage.wait(1.0);
    assert_eq!(
        stage.take_report_types(),
        ["in_app_form_result", "in_app_button_tap"]
    );
}

/// A form with a button that hands it in, and beside it whatever else a user
/// or the time can set off.
fn busy_scene() -> Value {
    let tapped = |name: &str, handler: Value| {
        label(
            name,
            json!({ "event_handlers": [with(handler, json!({ "type": "tap" }))] }),
        )
    };
    let set =
        |ttl: Option<f64>| json!({ "type": "set", "key": "seen", "value": 1, "ttl_seconds": ttl });
    let event = json!({ "type": "airship_action", "actions": { "ran": "it" } });
    let step = json!({ "type": "pager_step_navigation", "direction": "previous", "boundary_behavior": "ignore" });
    let turn = json!([{ "identifier": "turn", "delay": 0.5, "outcomes": [] }]);
    let mut pages = tour(
        label("first page", json!({})),
        label("second page", json!({})),
    );
    pages["view"]["items"][0]["view"]["items"][1]["automated_actions"] = turn;
    let other = with(
        form(
            "on_demand",
            vec![
                text("note", "text", false),
                button("check other", json!({ "button_click": ["form_validate"] })),
            ],
        ),
        json!({ "identifier": "other" }),
    );
    with_state(column(vec![
        form(
            "on_demand",
            vec![text("name", "text", false), check(), save()],
        ),
        button("idle", json!({})),
        tapped("nothing", json!({})),
        tapped("event", json!({ "outcomes": [event] })),
        tapped("stay", json!({ "state_actions": [set(None)] })),
        tapped("fade", json!({ "state_actions": [set(Some(0.5))] })),
        other,
        pages,
        tapped("edge", json!({ "outcomes": [step] })),
        button("bye", json!({ "button_click": ["dismiss"] })),
    ]))
}

/// Measured on the Web SDK with something done 0.5 to 0.7 seconds after the
/// tap that hands the form in.
#[test]
fn whatever_happens_in_the_scene_restarts_the_second_of_a_validation() {
    let begin = || {
        let mut stage = Stage::new(busy_scene());
        stage.lingers = true;
        stage
    };
    let handed_in_after = |stage: &mut Stage| {
        for tenths in 1..=30 {
            stage.wait(0.1);
            if stage
                .take_report_types()
                .contains(&"in_app_form_result".into())
            {
                return f64::from(tenths) / 10.;
            }
        }
        panic!("not handed in");
    };
    for (tapped, seconds) in [
        ("idle", 1.0),
        ("event", 1.0),
        ("stay", 1.0),
        ("edge", 1.0),
        ("check other", 1.0),
        // The new page has an automated action after another half second.
        ("next", 1.5),
        // Nothing comes of these.
        ("nothing", 0.5),
        ("save", 0.5),
        ("check", 0.5),
        ("first page", 0.5),
    ] {
        let mut stage = begin();
        stage.tap("save");
        stage.wait(0.5);
        stage.tap(tapped);
        assert_eq!(handed_in_after(&mut stage), seconds, "{tapped}");
    }

    let mut stage = begin();
    stage.tap("save");
    stage.wait(0.5);
    stage.type_text("note", "a");
    assert_eq!(handed_in_after(&mut stage), 1.0, "an edit in another form");

    // The time alone: a value that expires, and an automated action that does
    // nothing but be reported.
    for armed in ["fade", "next"] {
        let mut stage = begin();
        stage.tap(armed);
        stage.tap("save");
        assert_eq!(handed_in_after(&mut stage), 1.5, "{armed}");
    }
}

#[test]
fn whatever_happens_restarts_the_second_of_an_immediate_form_too() {
    let views = vec![text("name", "text", true), button("idle", json!({}))];
    let mut stage = Stage::new(form("immediate", views));
    stage.type_text("name", "Ada");
    stage.wait(0.5);
    stage.tap("idle");
    // The answer is judged now, which starts the second of the form once more.
    stage.wait(0.5);
    stage.wait(0.9);
    assert_eq!(form_status(&stage, "name"), FormStatus::Validating);
    stage.wait(0.1);
    assert_eq!(form_status(&stage, "name"), FormStatus::Valid);
}

/// Beside a story that goes on for ever the second would never be over. The web
/// lets the form be right at once then, and keeps it so when the user empties
/// the field.
#[test]
fn a_page_that_turns_by_itself_does_not_hold_up_an_immediate_form() {
    let turning = |identifier: &str| {
        json!({ "identifier": identifier, "view": label(identifier, json!({})),
            "automated_actions": [{ "identifier": "on", "delay": 0.4, "outcomes": [{
                "type": "pager_step_navigation", "direction": "next", "boundary_behavior": "wrap",
            }] }],
        })
    };
    let story = json!({
        "type": "pager_controller", "identifier": "story",
        "view": { "type": "pager", "items": [turning("one"), turning("two")] },
    });
    let views = vec![form("immediate", vec![text("name", "text", true)]), story];
    let mut stage = Stage::new(with_state(column(views)));
    let mut verdict = |text: &str| {
        stage.type_text("name", text);
        let mut waited = 0;
        while form_status(&stage, "name") == FormStatus::Validating && waited < 50 {
            stage.wait(0.1);
            waited += 1;
        }
        (form_status(&stage, "name"), waited)
    };
    assert_eq!(verdict("Ada"), (FormStatus::Valid, 10));
    assert_eq!(verdict(""), (FormStatus::Invalid, 10));
}

/// The button is reported, which restarts the second, and the scene is gone
/// before it is over. Other ways out leave the second alone.
#[test]
fn a_button_that_closes_the_scene_holds_the_answers_back() {
    let user = SceneEvent::DismissRequested(Resolution::UserDismissed);
    for (exit, by_button, told) in [
        (0.6, true, vec!["in_app_button_tap", "in_app_resolution"]),
        (
            0.6,
            false,
            vec![
                "in_app_form_result",
                "in_app_button_tap",
                "in_app_resolution",
            ],
        ),
        (
            1.6,
            true,
            vec![
                "in_app_button_tap",
                "in_app_form_result",
                "in_app_button_tap",
                "in_app_resolution",
            ],
        ),
    ] {
        let bye = button("bye", json!({ "button_click": ["dismiss"] }));
        let views = vec![text("name", "text", false), save(), bye];
        let fade = json!({ "type": "fade", "duration_milliseconds": exit * 1000.0 });
        let out = json!({ "out": fade });
        let mut stage = Stage::with_transition(out, form("on_demand", views));
        stage.send(SceneEvent::Displayed);
        stage.take();
        stage.lingers = true;
        stage.tap("save");
        stage.wait(0.7);
        match by_button {
            true => stage.tap("bye"),
            false => stage.send(user.clone()),
        }
        for _ in 0..(exit * 10.0) as usize {
            stage.wait(0.1);
        }
        stage.send(SceneEvent::Gone);
        assert_eq!(
            stage.take_report_types(),
            told,
            "{exit} s, by button: {by_button}"
        );
    }
}

/// Played on Web SDK 2.25.2 with exits of 0.9 to 1.1 s.
#[test]
fn answers_that_are_due_when_the_exit_is_over_stay_here() {
    for (exit, late, is_told) in [(1000, 0.0, false), (1000, 0.02, false), (1040, 0.0, true)] {
        let bye = button("bye", json!({ "button_click": ["dismiss"] }));
        let views = vec![text("name", "text", false), save(), bye];
        let fade = json!({ "out": { "type": "fade", "duration_milliseconds": exit } });
        let mut stage = Stage::with_transition(fade, form("on_demand", views));
        stage.send(SceneEvent::Displayed);
        stage.lingers = true;
        stage.tap("save");
        stage.wait(0.4);
        stage.tap("bye");
        stage.take();
        // Clocks tell that the time is over a little after it is.
        stage.wait(f64::from(exit) / 1000. + late);
        assert_eq!(stage.scene.next_deadline(), None);
        stage.send(SceneEvent::Gone);
        let has_told = stage
            .take_report_types()
            .contains(&"in_app_form_result".into());
        assert_eq!(has_told, is_told, "{exit} ms, {late} s late");
    }
}

/// An exit without a stated duration takes 300 ms, as on Web SDK 2.25.2. An
/// embedded scene has none.
#[test]
fn answers_stay_here_too_when_the_layout_does_not_say_how_long_the_exit_takes() {
    let out = |exit: Value| json!({ "out": exit });
    let fade = |duration: u32| json!({ "type": "fade", "duration_milliseconds": duration });
    for (kind, transition, is_told) in [
        ("modal", json!(null), false),
        ("modal", out(json!({ "type": "fade" })), false),
        ("modal", out(fade(1500)), true),
        ("banner", json!(null), false),
        ("banner", out(fade(1500)), true),
        ("embedded", json!(null), false),
        ("embedded", out(fade(1500)), false),
    ] {
        let bye = button("bye", json!({ "button_click": ["dismiss"] }));
        let views = vec![text("name", "text", false), save(), bye];
        let mut stage = Stage::presented(kind, transition.clone(), form("on_demand", views));
        stage.send(SceneEvent::Displayed);
        stage.lingers = true;
        stage.tap("save");
        stage.wait(0.4);
        stage.tap("bye");
        stage.take();
        // The clock of a host that was held up comes only now.
        stage.send(SceneEvent::Tick(Duration::from_millis(1200)));
        stage.send(SceneEvent::Gone);
        let has_told = stage
            .take_report_types()
            .contains(&"in_app_form_result".into());
        assert_eq!(has_told, is_told, "{kind} {transition}");
    }
}

/// In the order of the layout, whichever was pressed first, and one inside
/// another before that one.
#[test]
fn forms_that_are_due_together_are_handed_in_as_the_layout_has_them() {
    let named = |name: &str, more: Vec<Value>| {
        let mut views = vec![text(name, "text", false)];
        views.extend(more);
        let send = json!({ "button_click": ["form_submit"] });
        views.push(button(&format!("send {name}"), send));
        with(form("on_demand", views), json!({ "identifier": name }))
    };
    let order = ["a", "b in", "b", "c"];
    for pressed in [[0, 1, 2, 3], [3, 2, 1, 0], [2, 0, 3, 1]] {
        let views = vec![
            named("a", vec![]),
            named("b", vec![named("b in", vec![])]),
            named("c", vec![]),
        ];
        let mut stage = Stage::new(column(views));
        for index in pressed {
            stage.wait(0.1);
            stage.tap(&format!("send {}", order[index]));
        }
        stage.wait(1.0);
        let told = told(&mut stage).into_iter().map(|it| it.0);
        let sent: Vec<_> = told.filter(|it| it != "in_app_form_result").collect();
        assert_eq!(sent, order.map(|it| format!("send {it}")), "{pressed:?}");
    }
}

#[test]
fn a_button_that_needs_the_form_is_reported_without_its_metadata() {
    let metadata = json!({ "reporting_metadata": { "place": "footer" } });
    let buttons = [button("plain", json!({})), check(), save()];
    let mut views = vec![text("name", "text", false)];
    views.extend(buttons.map(|it| with(it, metadata.clone())));
    let mut stage = Stage::new(form("on_demand", views));
    for (name, reported) in [
        ("plain", metadata),
        ("check", json!({})),
        ("save", json!({})),
    ] {
        stage.tap(name);
        stage.wait(1.0);
        let mut taps = stage.take_reports();
        taps.retain(|it| it[0] == "in_app_button_tap");
        let body = with(json!({ "button_identifier": name }), reported);
        assert_eq!(taps, [json!(["in_app_button_tap", body])]);
    }
}

/// Inside another form it would only be an answer of that one.
#[test]
fn a_form_on_its_own_is_reported_also_when_its_submit_is_left_out() {
    let survey = json!({
        "type": "form_controller", "identifier": "survey",
        "view": column(vec![score("stars"), save()]),
    });
    let mut stage = Stage::waiting(survey);
    stage.send(SceneEvent::Displayed);
    choose_score(&mut stage, "stars", 9);
    stage.tap("save");
    stage.wait(1.0);
    let types: Vec<_> = told(&mut stage).into_iter().map(|it| it.0).collect();
    assert_eq!(
        types,
        [
            "in_app_form_display",
            "in_app_display",
            "in_app_form_result",
            "save"
        ]
    );
}

#[test]
fn a_button_of_a_child_form_is_reported_with_the_form_around_it() {
    let done = button("done", json!({ "button_click": ["form_submit"] }));
    let child = json!({
        "type": "form_controller", "identifier": "child",
        "view": column(vec![score("stars"), done]),
    });
    let mut stage = Stage::new(form("on_demand", vec![child, save()]));
    choose_score(&mut stage, "stars", 9);
    stage.tap("done");
    stage.wait(1.0);
    let contexts = stage.take().into_iter().filter_map(|it| match it {
        SceneEffect::Report { context, .. } => Some(context.to_json()["form"].clone()),
        _ => None,
    });
    assert_eq!(
        contexts.collect::<Vec<_>>(),
        [json!({
            "identifier": "survey", "type": "form", "response_type": "user_feedback",
            "submitted": false,
        })]
    );
}

#[test]
fn a_form_that_is_wrong_keeps_the_button_back_until_something_changes() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![traced(text("name", "text", true)), save(), submit()],
    ));
    stage.tap("save");
    stage.wait(1.0);
    assert_eq!(form_status(&stage, "name"), FormStatus::Invalid);
    assert_eq!(field_status(&stage, "name"), FieldStatus::Pending);
    assert!(stage.scene.shows_error(stage.id("name")));
    assert_eq!(ran(&mut stage), ["name error"]);

    stage.tap("save");
    assert_eq!(form_status(&stage, "name"), FormStatus::Invalid);
    stage.wait(5.0);
    assert_eq!(stage.take_reports(), Vec::<Value>::new(), "no tap either");

    stage.type_text("name", "Ada");
    assert_eq!(form_status(&stage, "name"), FormStatus::PendingValidation);
    assert!(!stage.scene.shows_error(stage.id("name")));
}

#[test]
fn a_button_for_valid_forms_follows_the_validation_on_demand() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![text("name", "text", true), check(), submit()],
    ));
    assert!(stage.is_enabled("send"), "nothing is known to be wrong");
    stage.tap("check");
    assert!(!stage.is_enabled("send"), "validating");
    stage.wait(1.0);
    assert!(!stage.is_enabled("send"), "invalid");
    stage.type_text("name", "Ada");
    assert!(stage.is_enabled("send"));
}

#[test]
fn a_button_for_valid_forms_follows_the_required_answers_of_an_immediate_form() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![
            text("name", "text", true),
            toggle("terms", true),
            text("email", "email", false),
            submit(),
        ],
    ));
    stage.tap("terms");
    assert!(!stage.is_enabled("send"), "the name is missing");
    stage.type_text("name", "Ada");
    assert!(stage.is_enabled("send"), "also while the text is checked");
    stage.tap("terms");
    assert!(!stage.is_enabled("send"));
    stage.tap("terms");
    assert!(stage.is_enabled("send"));

    stage.type_text("email", "nonsense");
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Invalid);
    assert_eq!(field_status(&stage, "email"), FieldStatus::Invalid);
    assert!(stage.is_enabled("send"), "it could be left out");
    stage.tap("send");
    stage.wait(5.0);
    assert_eq!(stage.take_reports(), Vec::<Value>::new());
}

#[test]
fn a_view_that_waits_for_the_form_does_not_hold_back_what_is_inside_it() {
    let waiting = |identifier: &str, view: Value| {
        let tapped = json!({ "type": "set", "key": identifier, "value": true });
        let more = json!({
            "identifier": identifier,
            "enabled": ["form_validation"],
            "event_handlers": [{ "type": "tap", "state_actions": [tapped] }],
        });
        with(view, more)
    };
    let inside = || {
        column(vec![
            setter("inner", "inner", json!(true)),
            toggle("news", false),
            text("note", "text", false),
        ])
    };
    let card = json!({ "type": "button_layout", "view": inside() });
    for outer in [card, inside()] {
        let words = waiting("words", label("Words", json!({})));
        let mut stage = Stage::new(with_state(form(
            "immediate",
            vec![text("name", "text", true), words, waiting("outer", outer)],
        )));
        let tapped = |stage: &mut Stage| {
            for view in ["Words", "outer", "inner"] {
                stage.tap(view);
            }
            ["words", "outer", "inner"].map(|key| stage.state("name")[key] == json!(true))
        };
        assert_eq!(tapped(&mut stage), [false, false, true]);
        stage.tap("news");
        stage.type_text("note", "Hi");
        let given = answers(&stage, "name");
        assert_eq!(given["news"]["value"], json!(true));
        assert_eq!(given["note"]["value"], json!("Hi"));

        stage.type_text("name", "Ada");
        assert_eq!(tapped(&mut stage), [true; 3]);
    }
}

/// The Web SDK switches off buttons and views with a tap handler, no inputs.
#[test]
fn an_input_does_not_go_by_its_enabled_list() {
    for behavior in ["pager_next", "pager_previous", "form_validation"] {
        let waiting = |view: Value| with(view, json!({ "enabled": [behavior] }));
        let around = |controller: Value, option: Value| {
            waiting(with(
                controller,
                json!({ "view": column(vec![waiting(option)]) }),
            ))
        };
        let mut stage = Stage::new(form(
            "immediate",
            vec![
                text("name", "text", true),
                waiting(toggle("toggle", false)),
                waiting(toggle_layout("layout", false)),
                around(choices("choices", false, &[]), checkbox("fish")),
                around(choice("choice", false, &[]), radio("red")),
                waiting(score("score")),
                waiting(dropdown("dropdown", false)),
                waiting(text("text", "text", false)),
                waiting(button("held", json!({}))),
            ],
        ));
        for input in [
            "toggle", "layout", "fish", "red", "score", "dropdown", "text",
        ] {
            assert!(stage.is_enabled(input), "{input} with {behavior}");
        }
        assert!(!stage.is_enabled("held"), "a button with {behavior}");

        for input in ["toggle", "layout", "fish", "red"] {
            stage.tap(input);
        }
        choose_score(&mut stage, "score", 7);
        choose_option(&mut stage, "dropdown", 1);
        stage.type_text("text", "Hi");
        let given = answers(&stage, "name");
        for (input, value) in [
            ("toggle", json!(true)),
            ("layout", json!(true)),
            ("choices", json!(["fish"])),
            ("choice", json!("red")),
            ("score", json!(7)),
            ("dropdown", json!("l")),
            ("text", json!("Hi")),
        ] {
            assert_eq!(given[input]["value"], value, "{input} with {behavior}");
        }
    }
}

/// So the tap changes the answer and does nothing else.
#[test]
fn the_tap_handler_of_an_input_goes_by_its_enabled_list() {
    for (behavior, runs) in [("form_submission", true), ("pager_next", false)] {
        let handled = |key: &str, view: Value| {
            let action = json!({ "type": "set", "key": key, "value": true });
            let more = json!({
                "enabled": [behavior],
                "event_handlers": [{ "type": "tap", "state_actions": [action] }],
            });
            with(view, more)
        };
        let mut stage = Stage::new(with_state(form(
            "on_demand",
            vec![
                handled("news tapped", toggle("news", false)),
                with(
                    choices("foods", false, &[]),
                    json!({ "view": handled("fish tapped", checkbox("fish")) }),
                ),
                handled("note tapped", text("note", "text", false)),
            ],
        )));
        for input in ["news", "fish", "note"] {
            stage.tap(input);
        }
        let given = answers(&stage, "news");
        assert_eq!(given["news"]["value"], json!(true));
        assert_eq!(given["foods"]["value"], json!(["fish"]));
        for key in ["news tapped", "fish tapped", "note tapped"] {
            let has_run = stage.state("news")[key] == json!(true);
            assert_eq!(has_run, runs, "{key} with {behavior}");
        }
        assert_eq!(stage.scene.is_tappable(stage.id("note")), runs);
        assert!(stage.scene.is_tappable(stage.id("news")));
    }
}

/// The views that a submission switches off, and those that never had a say, as
/// clicks beside the numbers of a score and on the frames of players showed.
#[test]
fn what_a_view_does_with_a_tap_of_its_own_before_and_after_the_submission() {
    let media = |kind: &str| {
        json!({
            "type": "media", "identifier": kind, "media_type": kind,
            "url": format!("https://example.com/{kind}"), "media_fit": "center_inside",
        })
    };
    let cases = [
        ("score", score("score"), [true, true]),
        ("text", text("text", "text", false), [true, false]),
        ("toggle", toggle("toggle", false), [true, false]),
        ("label", label("label", json!({})), [true, true]),
        ("image", media("image"), [true, true]),
        ("video", media("video"), [false, false]),
        ("youtube", media("youtube"), [false, false]),
        ("vimeo", media("vimeo"), [false, false]),
        (
            "web",
            json!({ "type": "web_view", "url": "web" }),
            [false, false],
        ),
    ];
    for (name, view, runs) in cases {
        let handler = json!({ "event_handlers": [
            { "type": "tap", "actions": { "tapped": name } }
        ] });
        let mut views = vec![with(view, handler), text("note", "text", false), save()];
        if name != "score" {
            views.push(score("stars"));
        }
        let mut stage = Stage::new(form("on_demand", views));
        for (sent, runs) in [false, true].into_iter().zip(runs) {
            if sent {
                let score = if name == "score" { "score" } else { "stars" };
                choose_score(&mut stage, score, 7);
                stage.tap_and_validate("save");
                assert_eq!(form_status(&stage, "note"), FormStatus::Submitted);
            }
            stage.take();
            assert_eq!(
                stage.scene.is_tappable(stage.id(name)),
                runs,
                "{name} {sent}"
            );
            stage.tap(name);
            assert_eq!(
                stage.take_actions().len(),
                usize::from(runs),
                "{name} {sent}"
            );
        }
    }
}

#[test]
fn a_score_takes_no_number_after_the_submission() {
    let mut stage = Stage::new(form("on_demand", vec![score("score"), save()]));
    choose_score(&mut stage, "score", 7);
    stage.tap_and_validate("save");
    choose_score(&mut stage, "score", 3);
    assert_eq!(answers(&stage, "score")["score"]["value"], json!(7));
}

#[test]
fn a_score_that_starts_at_a_fraction_reports_fractions_and_whole_numbers_as_such() {
    let look = json!({ "text_appearance": {} });
    for (start, end, chosen, value, attribute) in [
        (0.5, 3., Some(1.5), json!(1.5), "1.5"),
        (
            0.002,
            9.,
            Some(8.001999999999999),
            json!(8.001999999999999),
            "8.001999999999999",
        ),
        (0., 2.5, Some(2.), json!(2), "2"),
        (0.5, 3., None, json!(null), ""),
    ] {
        let rating = json!({
            "type": "score", "identifier": "stars", "attribute_name": { "channel": "rate" },
            "style": {
                "type": "number_range", "start": start, "end": end,
                "bindings": { "selected": look, "unselected": look },
            },
        });
        let mut stage = Stage::new(form("on_demand", vec![rating, save()]));
        let stars = stage.id("stars");
        if let Some(it) = chosen {
            choose_score(&mut stage, "stars", it);
        }
        for beside in [start - 1., start + 0.1, end + 0.5, f64::NAN] {
            choose_score(&mut stage, "stars", beside);
            assert_eq!(
                stage.scene.score(stars),
                chosen,
                "{start} to {end}, {beside}"
            );
        }
        stage.tap_and_validate("save");
        assert_eq!(
            answers(&stage, "stars")["stars"]["value"].to_string(),
            value.to_string()
        );
        let sent = stage.effects.iter().find_map(|it| match it {
            SceneEffect::SetAttributes(changes) => Some(&changes[0].value),
            _ => None,
        });
        let expected = chosen.map(|_| AttributeValue::Text(attribute.into()));
        assert_eq!(sent, expected.as_ref(), "{start} to {end}");
    }
}

#[test]
fn every_change_of_an_answer_runs_on_edit() {
    for mode in MODES {
        let views = vec![
            traced(text("name", "text", true)),
            traced(choices("foods", false, &["fish", "rice"])),
            traced(choice("color", false, &["red", "blue"])),
            traced(score("stars")),
            traced(dropdown("size", false)),
            traced(toggle_layout("layout", false)),
            traced(toggle("news", false)),
        ];
        let mut stage = Stage::new(form(mode, views));
        assert_eq!(ran(&mut stage), Vec::<String>::new());
        stage.type_text("name", "A");
        stage.type_text("name", "Ad");
        stage.tap("fish");
        stage.tap("fish");
        // The Web SDK takes a tap on the chosen option for an answer too.
        stage.tap("red");
        stage.tap("red");
        choose_score(&mut stage, "stars", 3);
        choose_score(&mut stage, "stars", 3);
        choose_option(&mut stage, "size", 1);
        choose_option(&mut stage, "size", 1);
        stage.tap("layout");
        stage.tap("news");
        assert_eq!(
            ran(&mut stage),
            [
                "name edit",
                "name edit",
                "foods edit",
                "foods edit",
                "color edit",
                "color edit",
                "stars edit",
                "stars edit",
                "size edit",
                "layout edit",
            ],
            "{mode}"
        );
    }
}

#[test]
fn the_verdict_on_a_form_runs_the_signal_of_every_input() {
    let views = |required: bool| -> Vec<Value> {
        let mut views: Vec<_> = one_of_each(required).into_iter().map(traced).collect();
        views.push(check());
        views
    };
    for (mode, required, signals) in [
        // Nobody has to answer these, but only some count as answered.
        (
            "on_demand",
            false,
            vec!["choices valid", "text valid", "number valid", "email valid"],
        ),
        (
            "immediate",
            false,
            vec!["choices valid", "text valid", "number valid", "email valid"],
        ),
        (
            "on_demand",
            true,
            vec![
                "choices error",
                "choice error",
                "score error",
                "dropdown error",
                "text error",
                "number error",
                "email error",
                "phone error",
            ],
        ),
        ("immediate", true, vec![]),
    ] {
        let mut stage = Stage::new(form(mode, views(required)));
        stage.tap("check");
        assert_eq!(ran(&mut stage), Vec::<String>::new());
        stage.wait(1.0);
        assert_eq!(ran(&mut stage), signals, "{mode}, required: {required}");
        stage.tap("check");
        stage.wait(1.0);
        assert_eq!(ran(&mut stage), Vec::<String>::new(), "nothing is new");
    }
}

#[test]
fn an_input_that_comes_into_play_later_learns_the_verdict_then() {
    let pages = tour(
        traced(text("first", "text", false)),
        traced(text("second", "text", true)),
    );
    let mut stage = Stage::new(form("on_demand", vec![pages, check(), save()]));
    stage.tap("check");
    stage.wait(1.0);
    assert_eq!(ran(&mut stage), ["first valid"]);
    stage.tap("next");
    assert_eq!(ran(&mut stage), ["first valid", "second error"]);
    assert_eq!(form_status(&stage, "second"), FormStatus::Valid);

    // The form was found right without the second page, so it goes out.
    stage.tap("save");
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"],
        json!({ "first": { "type": "text_input", "value": "" } })
    );
}

#[test]
fn the_state_follows_the_page_also_after_the_form_was_handed_in() {
    let pages = tour(text("first", "text", false), text("second", "text", false));
    let mut stage = Stage::new(form("on_demand", vec![pages, save()]));
    let shown = |stage: &Stage| answers(stage, "save").keys().cloned().collect::<Vec<_>>();
    stage.tap("next");
    stage.tap("save");
    stage.wait(1.0);
    assert_eq!(form_status(&stage, "save"), FormStatus::Submitted);
    assert_eq!(shown(&stage), ["first", "second"]);
    stage.tap("back");
    assert_eq!(shown(&stage), ["first"]);
    stage.tap("next");
    assert_eq!(shown(&stage), ["first", "second"]);
}

#[test]
fn a_child_form_that_was_handed_in_keeps_its_answers_when_the_page_changes() {
    let pages = tour(text("first", "text", false), text("second", "text", false));
    let child = json!({
        "type": "form_controller", "identifier": "child", "view": column(vec![pages, save()]),
    });
    let mut stage = Stage::new(form("on_demand", vec![child, submit()]));
    stage.tap("next");
    stage.tap("save");
    stage.wait(1.0);
    stage.tap("back");
    stage.tap("send");
    stage.wait(1.0);
    let result = form_result(&mut stage);
    let child = &result["forms"]["survey"]["children"]["child"]["children"];
    let answer = json!({ "type": "text_input", "value": "" });
    assert_eq!(child, &json!({ "first": answer, "second": answer }));
}

#[test]
fn a_form_without_inputs_is_never_handed_in() {
    for mode in MODES {
        let mut stage = Stage::new(form(mode, vec![save(), submit()]));
        stage.tap("save");
        assert!(stage.is_enabled("send"), "{mode}");
        stage.wait(5.0);
        assert_eq!(form_status(&stage, "save"), FormStatus::PendingValidation);
        assert_eq!(stage.take_reports(), Vec::<Value>::new());
    }
}

#[test]
fn a_result_holds_the_answers_that_are_right_as_they_were_given() {
    let mut views = one_of_each(false);
    views.push(text("blank", "text", true));
    views.push(text("greeting", "text_multiline", true));
    views.push(save());
    let mut stage = Stage::new(form("on_demand", views));
    stage.type_text("blank", "   ");
    stage.type_text("greeting", " hello ");
    stage.wait(1.0);
    stage.tap("save");
    stage.wait(1.0);
    let result = form_result(&mut stage);
    assert_eq!(
        result["forms"]["survey"]["children"],
        json!({
            "toggle": { "type": "toggle", "value": false },
            "layout": { "type": "toggle", "value": false },
            "choices": { "type": "multiple_choice", "value": [] },
            "text": { "type": "text_input", "value": "" },
            "number": { "type": "text_input", "value": "" },
            "blank": { "type": "text_input", "value": "   " },
            "greeting": { "type": "text_input", "value": " hello " },
        }),
        "an untouched choice, address or number is no answer"
    );
}

/// The state shows a parent what its child forms hold, in the words of the web.
#[test]
fn a_child_form_shows_its_answers_to_its_parent_once_it_is_handed_in() {
    let child = |kind: Value, view: Value, button_name: &str| {
        let done = button(button_name, json!({ "button_click": ["form_submit"] }));
        with(kind, json!({ "view": column(vec![view, done]) }))
    };
    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            text("name", "text", false),
            child(
                json!({ "type": "form_controller", "identifier": "address" }),
                text("street", "text", true),
                "keep address",
            ),
            child(
                json!({
                    "type": "nps_form_controller", "identifier": "rating",
                    "nps_identifier": "stars", "response_type": "nps",
                }),
                score("stars"),
                "keep rating",
            ),
            save(),
        ],
    ));
    stage.type_text("street", "Main");
    stage.wait(1.0);
    choose_score(&mut stage, "stars", 9);
    assert!(!answers(&stage, "name").contains_key("address"));
    stage.tap("keep address");
    stage.tap("keep rating");
    stage.wait(1.0);
    let children = answers(&stage, "name");
    assert_eq!(
        children["address"],
        json!({
            "type": "form",
            "value": { "children": { "street": { "type": "text_input", "value": "Main" } } },
            "status": { "type": "valid" },
        })
    );
    assert_eq!(
        children["rating"],
        json!({
            "type": "nps_form",
            "value": { "children": { "stars": { "type": "score", "value": 9 } } },
            "status": { "type": "valid" },
        })
    );
    assert_eq!(form_status(&stage, "name"), FormStatus::PendingValidation);

    stage.take();
    stage.tap("save");
    stage.wait(1.0);
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"]["rating"],
        json!({
            "type": "nps", "response_type": "nps", "score_id": "stars",
            "children": { "stars": { "type": "score", "value": 9 } },
        })
    );
}

/// Android has both, the Web SDK neither.
#[test]
fn the_state_of_a_form_names_neither_its_type_nor_its_score() {
    for more in [
        json!({ "type": "form_controller" }),
        json!({ "type": "nps_form_controller", "nps_identifier": "stars" }),
    ] {
        let stage = Stage::new(with(form("on_demand", vec![score("stars")]), more));
        assert_eq!(
            stage.state("stars")["$forms"]["current"],
            json!({
                "data": { "children": { "stars": {
                    "type": "score", "status": { "type": "pending_validation" },
                } } },
                "status": { "type": "pending_validation" },
            })
        );
    }
}

/// What the layout calls its answers decides, not the type of the view. An NPS
/// form that names no score is handed in without a result.
#[test]
fn a_form_is_handed_in_as_what_its_response_type_says() {
    let feedback = json!({ "type": "form", "response_type": "user_feedback" });
    let nps = json!({ "type": "nps", "response_type": "nps", "score_id": "stars" });
    for (kind, said, result) in [
        ("form_controller", json!({}), Some(&feedback)),
        (
            "form_controller",
            json!({ "response_type": "user_feedback" }),
            Some(&feedback),
        ),
        (
            "form_controller",
            json!({ "response_type": "nps", "nps_identifier": "stars" }),
            None,
        ),
        (
            "nps_form_controller",
            json!({ "nps_identifier": "stars" }),
            Some(&feedback),
        ),
        (
            "nps_form_controller",
            json!({ "response_type": "user_feedback", "nps_identifier": "stars" }),
            Some(&feedback),
        ),
        (
            "nps_form_controller",
            json!({ "response_type": "nps", "nps_identifier": "stars" }),
            Some(&nps),
        ),
        (
            "nps_form_controller",
            json!({ "response_type": "nps" }),
            None,
        ),
    ] {
        let survey = json!({
            "type": kind, "identifier": "survey", "submit": "submit_event",
            "view": column(vec![score("stars"), save()]),
        });
        let mut stage = Stage::waiting(with(survey, said.clone()));
        stage.send(SceneEvent::Displayed);
        let shown = stage.take().into_iter().find_map(|it| match it {
            SceneEffect::Report {
                report, context, ..
            } => (report.event_type() == "in_app_form_display")
                .then(|| [report.body(), Value::Object(context.to_json())]),
            _ => None,
        });
        let [display, context] = shown.unwrap();
        let form_type = match said["response_type"].as_str() {
            Some("nps") => "nps",
            _ => "form",
        };
        assert_eq!(display["form_type"], form_type, "{kind} {said}");
        assert_eq!(display["form_response_type"], said["response_type"]);
        assert_eq!(context["form"]["type"], form_type, "{kind} {said}");
        choose_score(&mut stage, "stars", 9);
        stage.tap("save");
        stage.wait(1.0);
        assert_eq!(form_status(&stage, "save"), FormStatus::Submitted);
        let reports = stage.take_reports();
        let handed_in = reports.iter().find(|it| it[0] == "in_app_form_result");
        let stars = json!({ "children": { "stars": { "type": "score", "value": 9 } } });
        assert_eq!(
            handed_in.map(|it| it[1]["forms"]["survey"].clone()),
            result.map(|it| with(it.clone(), stars)),
            "{kind} {said}"
        );
    }
}

/// Here the view decides, and the words of the layout stay.
#[test]
fn a_child_form_that_names_its_score_is_an_nps_form_to_its_parent() {
    for (kind, said, result) in [
        ("form_controller", json!({}), json!({ "type": "form" })),
        (
            "form_controller",
            json!({ "response_type": "nps", "nps_identifier": "stars" }),
            json!({ "type": "form", "response_type": "nps" }),
        ),
        (
            "nps_form_controller",
            json!({ "nps_identifier": "stars" }),
            json!({ "type": "nps", "score_id": "stars" }),
        ),
        (
            "nps_form_controller",
            json!({ "response_type": "user_feedback", "nps_identifier": "stars" }),
            json!({ "type": "nps", "response_type": "user_feedback", "score_id": "stars" }),
        ),
        (
            "nps_form_controller",
            json!({ "response_type": "nps" }),
            json!({ "type": "form", "response_type": "nps" }),
        ),
    ] {
        let done = button("done", json!({ "button_click": ["form_submit"] }));
        let child = json!({
            "type": kind, "identifier": "child", "view": column(vec![score("stars"), done]),
        });
        let views = vec![with(child, said.clone()), save()];
        let mut stage = Stage::new(form("on_demand", views));
        choose_score(&mut stage, "stars", 9);
        stage.tap("done");
        stage.wait(1.0);
        let in_state = match result["type"].as_str() {
            Some("nps") => "nps_form",
            _ => "form",
        };
        assert_eq!(answers(&stage, "save")["child"]["type"], in_state);
        stage.tap("save");
        stage.wait(1.0);
        let stars = json!({ "children": { "stars": { "type": "score", "value": 9 } } });
        assert_eq!(
            form_result(&mut stage)["forms"]["survey"]["children"]["child"],
            with(result, stars),
            "{kind} {said}"
        );
    }
}

#[test]
fn a_text_that_is_kept_secret_is_hidden_from_airship_only() {
    let secret = with(
        text("secret", "text", true),
        json!({ "redact_input": true }),
    );
    let mut stage = Stage::new(form("on_demand", vec![secret, save()]));
    stage.type_text("secret", "hush");
    assert_eq!(answers(&stage, "secret")["secret"]["value"], "hush");
    stage.tap("save");
    stage.wait(2.0);
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"]["secret"],
        json!({ "type": "text_input", "value": "REDACTED", "is_redacted": true })
    );
}

#[test]
fn a_secret_that_is_empty_is_hidden_too() {
    let secret = |name| with(text(name, "text", false), json!({ "redact_input": true }));
    for mode in MODES {
        let views = vec![secret("untouched"), secret("emptied"), save()];
        let mut stage = Stage::new(form(mode, views));
        stage.type_text("emptied", "hush");
        stage.type_text("emptied", "");
        stage.tap("save");
        stage.wait(1.0);
        let hidden = json!({ "type": "text_input", "value": "REDACTED", "is_redacted": true });
        assert_eq!(
            form_result(&mut stage)["forms"]["survey"]["children"],
            json!({ "untouched": hidden, "emptied": hidden }),
            "{mode}"
        );
    }
}

#[test]
fn a_number_that_cannot_be_checked_holds_the_form_until_the_button_asks_again() {
    let mut stage = Stage::new(form("on_demand", vec![traced(sms(true)), save()]));
    stage.type_text("phone", "5551234567");
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Unavailable);
    assert_eq!(field_status(&stage, "phone"), FieldStatus::Error);
    assert_eq!(form_status(&stage, "phone"), FormStatus::PendingValidation);
    assert_eq!(stage.scene.next_deadline(), None, "nobody asked for it");

    stage.tap("save");
    stage.answer_check(InputVerdict::Unavailable);
    stage.wait(1.0);
    assert_eq!(form_status(&stage, "phone"), FormStatus::Error);
    assert_eq!(ran(&mut stage), ["phone error"]);
    stage.wait(60.0);
    assert_eq!(stage.take(), []);

    stage.tap("save");
    stage.answer_check(InputVerdict::Valid("15551234567".into()));
    stage.wait(1.0);
    assert_eq!(
        form_result(&mut stage)["forms"]["survey"]["children"]["phone"]["value"],
        "15551234567"
    );
}

#[test]
fn an_immediate_form_asks_again_by_itself_about_a_number_that_could_not_be_checked() {
    let mut stage = Stage::new(form("immediate", vec![sms(true)]));
    stage.type_text("phone", "5551234567");
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Unavailable);
    assert_eq!(form_status(&stage, "phone"), FormStatus::Error);
    stage.wait(3.0);
    assert_eq!(form_status(&stage, "phone"), FormStatus::Validating);
    stage.answer_check(InputVerdict::Valid("15551234567".into()));
    stage.wait(1.0);
    assert_eq!(form_status(&stage, "phone"), FormStatus::Valid);
}

#[test]
fn another_country_has_the_number_checked_again_without_a_signal() {
    let mut stage = Stage::new(form("on_demand", vec![traced(sms(true)), save()]));
    stage.type_text("phone", "5551234567");
    assert_eq!(ran(&mut stage), ["phone edit"]);
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Valid("15551234567".into()));
    let input = stage.id("phone");
    stage.send(SceneEvent::SmsLocaleSelected { input, index: 1 });
    assert_eq!(field_status(&stage, "phone"), FieldStatus::Validating);
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Valid("335551234567".into()));
    assert_eq!(field_status(&stage, "phone"), FieldStatus::Valid);
    assert_eq!(ran(&mut stage), Vec::<String>::new());
}

#[test]
fn an_attribute_gets_the_answer_as_it_was_typed() {
    let kept = |view: Value| {
        let name = view["identifier"].clone();
        with(view, json!({ "attribute_name": { "contact": name } }))
    };
    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            kept(text("word", "text", true)),
            kept(text("number", "number", true)),
            kept(text("untouched", "text", false)),
            kept(sms(true)),
            kept(text("email", "email", true)),
            kept(score("stars")),
            save(),
        ],
    ));
    stage.type_text("word", " word ");
    stage.type_text("number", "12");
    stage.type_text("phone", "5551234567");
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Valid("15551234567".into()));
    stage.type_text("email", " a@example.com ");
    stage.wait(1.0);
    stage.answer_check(InputVerdict::Valid("a@example.com".into()));
    choose_score(&mut stage, "stars", 1);
    stage.tap("save");
    stage.wait(1.0);
    let changes = stage.take().into_iter().find_map(|it| match it {
        SceneEffect::SetAttributes(changes) => Some(changes),
        _ => None,
    });
    let sent: Vec<_> = changes
        .unwrap()
        .into_iter()
        .map(|it| (it.name.contact.unwrap(), it.value))
        .collect();
    let is = |name: &str, value: &str| (name.to_owned(), AttributeValue::Text(value.into()));
    assert_eq!(
        sent,
        [
            is("word", " word "),
            is("number", "12"),
            is("phone", "5551234567"),
            is("email", "a@example.com"),
            is("stars", "1"),
        ]
    );
}

/// Four pages that stand below the inputs of a form, each of which turns them by `turn` as soon as
/// it is right. The second page runs `at_two` when it shows.
fn turning(mode: &str, inputs: &[&str], turn: &Value, at_two: &[Value]) -> Stage {
    let turning = |name: &&str| {
        let mut view = traced(text(name, "text", true));
        let outcomes = view["on_valid"]["outcomes"].as_array_mut().unwrap();
        outcomes.push(turn.clone());
        view
    };
    let page = |name: &str, view: Value| json!({ "identifier": name, "view": view });
    let first = column(inputs.iter().map(turning).collect());
    let mut pages = vec![page("one", first)];
    pages.extend(["two", "three", "four"].map(|name| page(name, label(name, json!({})))));
    pages[1]["display_outcomes"] = json!(at_two);
    let mut stage = Stage::new(form(
        mode,
        vec![
            json!({
                "type": "pager_controller", "identifier": "tour",
                "view": column(vec![json!({ "type": "pager", "items": pages })]),
            }),
            check(),
        ],
    ));
    for name in inputs {
        stage.type_text(name, "a");
    }
    stage.wait(1.0);
    if mode == "on_demand" {
        stage.tap("check");
    }
    stage.wait(1.0);
    stage
}

/// On the web that goes on for ever, or until the page gives up. Every turn brings a new verdict,
/// and here one that was brought by another one counts once in the same situation.
#[test]
fn a_right_answer_that_turns_pages_in_a_circle_comes_to_rest() {
    let step = |direction: &str, at_end: &str| {
        json!({
            "type": "pager_step_navigation", "direction": direction, "boundary_behavior": at_end,
        })
    };
    let valid = |stage: &mut Stage| {
        let ran = ran(stage).into_iter();
        ran.filter(|it| it.ends_with("valid")).count()
    };
    let circles = [
        ("around", step("next", "wrap"), vec![]),
        (
            "back from the page",
            step("next", "ignore"),
            vec![step("previous", "ignore")],
        ),
    ];
    for mode in MODES {
        for (inputs, to_the_end) in [(&["a"][..], 4), (&["a", "b"], 6)] {
            let mut stage = turning(mode, inputs, &step("next", "ignore"), &[]);
            let straight = valid(&mut stage);
            assert_eq!(straight, to_the_end, "{mode}, {inputs:?}");
            for (circle, turn, at_two) in &circles {
                let what = format!("{mode}, {inputs:?}, {circle}");
                let mut stage = turning(mode, inputs, turn, at_two);
                let runs = valid(&mut stage);
                assert!((2..=12 * inputs.len()).contains(&runs), "{what}: {runs}");
                stage.wait(5.0);
                assert_eq!(valid(&mut stage), 0, "{what}, later");
            }
        }
    }
}
