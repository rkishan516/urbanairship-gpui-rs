//! Which questions belong to a form, when a form reports its display, and which
//! form the reports name. The rules are those that the Web SDK 2.25.2 was seen
//! to follow.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::scene::{FormStatus, SceneEffect, SceneEvent};
use serde_json::{Value, json};
use support::form::{
    MODES, answers, check, form, form_result, form_status, ran, save, submit, text, toggle, tour,
    traced, with,
};
use support::stage::{Stage, button, column, key_equals, label, setter, with_state};

/// Keeps a view off the screen while [`screen`] does not show it.
fn hidden(view: Value) -> Value {
    let shown = key_equals("shown", true.into());
    let visibility = json!({ "default": false, "invert_when_state_matches": shown });
    with(view, json!({ "visibility": visibility }))
}

/// Buttons that switch the hidden views on and off.
fn screen(view: Value) -> Value {
    with_state(column(vec![
        view,
        setter("show", "shown", true.into()),
        setter("hide", "shown", false.into()),
    ]))
}

/// Hands in an answer to the form around it.
fn child_form(views: Vec<Value>) -> Value {
    json!({ "type": "form_controller", "identifier": "child", "view": column(views) })
}

/// A form that is handed in by itself.
fn own_form(identifier: &str, views: Vec<Value>) -> Value {
    with(
        form("on_demand", views),
        json!({ "identifier": identifier }),
    )
}

/// The questions that count for the form around `inside`.
fn questions(stage: &Stage, inside: &str) -> Vec<String> {
    answers(stage, inside).keys().cloned().collect()
}

/// The forms that reported their display since the last look.
fn displayed(stage: &mut Stage) -> Vec<String> {
    let mut reports = stage.take_reports();
    reports.retain(|it| it[0] == "in_app_form_display");
    let forms = reports.iter().map(|it| it[1]["form_identifier"].as_str());
    forms.map(|it| it.unwrap().to_owned()).collect()
}

/// The form that each report since the last look names.
fn named(stage: &mut Stage) -> Vec<Value> {
    let effects = stage.take().into_iter();
    effects
        .filter_map(|it| match it {
            SceneEffect::Report { report, context } => {
                let context = Value::Object(context.to_json());
                let form = &context["form"];
                Some(json!([
                    report.event_type(),
                    form["identifier"],
                    form["submitted"]
                ]))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_question_that_was_never_shown_does_not_hold_the_form_back() {
    let name = || text("name", "text", false);
    let late = || text("late", "text", true);
    for mode in MODES {
        for late in [hidden(late()), hidden(column(vec![late()]))] {
            let views = vec![name(), late, submit()];
            let mut stage = Stage::new(screen(form(mode, views)));
            stage.type_text("name", "Ada");
            stage.wait(2.0);
            assert_eq!(questions(&stage, "name"), ["name"], "{mode}");
            assert!(stage.is_enabled("send"), "{mode}");
            stage.tap("send");
            stage.wait(1.0);
            assert_eq!(
                form_result(&mut stage)["forms"]["survey"]["children"],
                json!({ "name": { "type": "text_input", "value": "Ada" } })
            );
        }
    }

    let child = child_form(vec![name(), hidden(late()), save()]);
    let mut stage = Stage::new(screen(form("on_demand", vec![child, submit()])));
    stage.tap("save");
    stage.wait(1.0);
    assert_eq!(
        answers(&stage, "send")["child"]["value"],
        json!({ "children": { "name": { "type": "text_input", "value": "" } } })
    );
}

#[test]
fn a_question_belongs_to_the_form_from_the_first_time_it_shows() {
    for mode in MODES {
        let views = vec![hidden(text("late", "text", true)), save()];
        let mut stage = Stage::new(screen(form(mode, views)));
        stage.tap("save");
        stage.wait(1.0);
        assert_eq!(form_status(&stage, "save"), FormStatus::PendingValidation);

        stage.tap("show");
        stage.tap("hide");
        stage.tap("save");
        stage.wait(1.0);
        assert_eq!(questions(&stage, "save"), ["late"], "{mode}");
        assert_eq!(form_status(&stage, "save"), FormStatus::Invalid, "{mode}");

        stage.tap("show");
        stage.type_text("late", "yes");
        stage.wait(2.0);
        stage.tap("hide");
        stage.take();
        stage.tap("save");
        stage.wait(1.0);
        assert_eq!(
            form_result(&mut stage)["forms"]["survey"]["children"],
            json!({ "late": { "type": "text_input", "value": "yes" } }),
            "{mode}: a hidden question keeps its answer"
        );
    }
}

#[test]
fn a_valid_form_stays_valid_when_a_question_joins_it() {
    for (mode, signals, is_enabled) in [
        ("on_demand", vec!["late error"], true),
        ("immediate", vec![], false),
    ] {
        let views = vec![
            text("name", "text", false),
            hidden(traced(text("late", "text", true))),
            check(),
            save(),
            submit(),
        ];
        let mut stage = Stage::new(screen(form(mode, views)));
        stage.tap("check");
        stage.wait(1.0);
        assert_eq!(form_status(&stage, "name"), FormStatus::Valid);
        assert_eq!(ran(&mut stage), Vec::<String>::new());

        stage.tap("show");
        assert_eq!(ran(&mut stage), signals, "{mode}");
        assert_eq!(form_status(&stage, "name"), FormStatus::Valid);
        assert_eq!(stage.is_enabled("send"), is_enabled, "{mode}");
        stage.tap("save");
        assert_eq!(
            form_result(&mut stage)["forms"]["survey"]["children"],
            json!({ "name": { "type": "text_input", "value": "" } })
        );
    }
}

/// A verdict reaches a question only while it shows, and each time that it comes
/// back to a form that has one.
#[test]
fn a_hidden_question_learns_the_verdict_when_it_comes_back() {
    let views = vec![hidden(traced(text("late", "text", true))), check()];
    let mut stage = Stage::new(screen(form("on_demand", views)));
    stage.tap("show");
    stage.type_text("late", "yes");
    stage.wait(1.0);
    stage.tap("hide");
    stage.take();
    stage.tap("check");
    stage.wait(1.0);
    assert_eq!(form_status(&stage, "late"), FormStatus::Valid);
    assert_eq!(ran(&mut stage), Vec::<String>::new());
    for _ in 0..2 {
        stage.tap("show");
        assert_eq!(ran(&mut stage), ["late valid"]);
        stage.tap("hide");
        assert_eq!(ran(&mut stage), Vec::<String>::new());
    }
}

/// The state holds no answers yet when a scene is built, so the question shows
/// for that moment, whatever the host says before the scene is on screen.
#[test]
fn a_question_that_an_untouched_answer_hides_belongs_to_the_form() {
    let untouched = json!({
        "scope": ["$forms", "current", "data", "children", "wants", "value"],
        "value": { "equals": false },
    });
    let visibility = json!({ "default": true, "invert_when_state_matches": untouched });
    let late = with(
        traced(text("late", "text", true)),
        json!({ "visibility": visibility }),
    );
    for host in [
        None,
        Some(SceneEvent::TextInferenceChanged { is_available: true }),
    ] {
        let views = vec![toggle("wants", false), late.clone(), check()];
        let mut stage = Stage::waiting(form("on_demand", views));
        host.into_iter().for_each(|it| stage.send(it));
        stage.send(SceneEvent::Displayed);
        assert!(!stage.is_visible("late"));
        stage.tap("check");
        stage.wait(1.0);
        assert_eq!(form_status(&stage, "wants"), FormStatus::Invalid);
        assert_eq!(ran(&mut stage), Vec::<String>::new());
    }
}

/// Nobody saw a question that shows only until the host says that it has a model.
#[test]
fn a_question_that_the_host_hides_before_the_scene_shows_is_no_part_of_the_form() {
    let has_model = json!({
        "scope": ["$ai", "current", "text_input_inference"], "value": { "equals": true },
    });
    let visibility = json!({ "default": true, "invert_when_state_matches": has_model });
    let topic = with(
        text("topic", "text", true),
        json!({ "visibility": visibility }),
    );
    let views = vec![text("feedback", "text", false), topic, save()];
    let mut stage = Stage::waiting(form("on_demand", views));
    stage.send(SceneEvent::TextInferenceChanged { is_available: true });
    stage.send(SceneEvent::Displayed);
    assert_eq!(questions(&stage, "save"), ["feedback"]);
    stage.tap("save");
    stage.wait(1.0);
    assert_eq!(form_status(&stage, "save"), FormStatus::Submitted);
}

#[test]
fn a_form_reports_its_display_with_its_first_question() {
    let survey = |views| form("on_demand", views);
    let name = || text("name", "text", false);
    let intro = || label("intro", json!({}));
    let never: [&[&str]; 3] = [&[], &[], &[]];
    let at_once: [&[&str]; 3] = [&["survey"], &[], &[]];
    let when_shown: [&[&str]; 3] = [&[], &["survey"], &[]];
    for (what, view, [at_first, shown, shown_again]) in [
        ("no question", survey(vec![submit()]), never),
        ("a question", survey(vec![name()]), at_once),
        ("a hidden one", survey(vec![hidden(name())]), when_shown),
        (
            "a hidden one in a child form",
            survey(vec![child_form(vec![hidden(name())])]),
            when_shown,
        ),
        (
            "one on the second page",
            survey(vec![tour(intro(), name())]),
            at_once,
        ),
        (
            "a form on the second page",
            tour(intro(), survey(vec![name()])),
            at_once,
        ),
        (
            "a form that is hidden itself",
            hidden(survey(vec![name()])),
            [&[], &["survey"], &["survey"]],
        ),
        (
            "a form with nothing but another form",
            survey(vec![own_form("inner", vec![name()])]),
            [&["inner"], &[], &[]],
        ),
        (
            "a form around another one",
            survey(vec![
                name(),
                own_form("inner", vec![text("word", "text", false)]),
            ]),
            [&["inner", "survey"], &[], &[]],
        ),
    ] {
        let mut stage = Stage::waiting(screen(view));
        stage.send(SceneEvent::Displayed);
        assert_eq!(displayed(&mut stage), at_first, "{what}");
        stage.tap("show");
        assert_eq!(displayed(&mut stage), shown, "{what}, shown");
        stage.tap("hide");
        stage.tap("show");
        assert_eq!(displayed(&mut stage), shown_again, "{what}, shown again");
    }
}

#[test]
fn reports_name_the_form_that_was_shown_or_handed_in_last() {
    let poke = || button("poke", json!({}));
    let filled = |name: &str, more| {
        let mut views = vec![text(&format!("{name} word"), "text", false)];
        views.extend(more);
        own_form(name, views)
    };

    let mut stage = Stage::new(column(vec![
        filled("first", vec![poke(), save()]),
        filled("second", vec![]),
    ]));
    stage.tap("poke");
    assert_eq!(
        named(&mut stage),
        [json!(["in_app_button_tap", "second", false])]
    );
    stage.tap("save");
    stage.wait(1.0);
    stage.tap("poke");
    assert_eq!(
        named(&mut stage),
        [
            json!(["in_app_form_result", "first", true]),
            json!(["in_app_button_tap", "first", true]),
            json!(["in_app_button_tap", "first", true]),
        ]
    );

    let inner = filled("inner", vec![poke()]);
    let mut stage = Stage::new(filled("outer", vec![inner]));
    stage.tap("poke");
    assert_eq!(
        named(&mut stage),
        [json!(["in_app_button_tap", "outer", false])]
    );

    let mut stage = Stage::new(form("on_demand", vec![poke()]));
    stage.tap("poke");
    assert_eq!(
        named(&mut stage),
        [json!(["in_app_button_tap", null, null])],
        "a form without a question is never shown"
    );
}
