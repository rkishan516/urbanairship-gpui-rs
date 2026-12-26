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

/// Forms that are handed in by themselves, each inside the one before, with a
/// question that sets an attribute and a button that sends it.
fn nested(mode: &str, names: &[&str]) -> Value {
    let (name, rest) = names.split_first().unwrap();
    let question = with(
        text(&format!("{name} word"), "text", true),
        json!({ "attribute_name": { "channel": name } }),
    );
    let send = button(
        &format!("send {name}"),
        json!({ "button_click": ["form_submit"] }),
    );
    let mut views = vec![question, send];
    if !rest.is_empty() {
        views.push(nested(mode, rest));
    }
    with(form(mode, views), json!({ "identifier": name }))
}

/// The results since the last look, each with its answers and with the
/// attributes that went out with it.
fn sent(stage: &mut Stage) -> Vec<(String, Vec<String>, Vec<String>)> {
    let mut sent = Vec::new();
    for effect in stage.take() {
        match effect {
            SceneEffect::Report { report, .. } if report.event_type() == "in_app_form_result" => {
                let forms = report.body()["forms"].as_object().unwrap().clone();
                let (name, form) = forms.into_iter().next().unwrap();
                let answers = form["children"].as_object().unwrap().keys().cloned();
                sent.push((name, answers.collect(), Vec::new()));
            }
            SceneEffect::SetAttributes(changes) => {
                let names = changes.into_iter().map(|it| it.name.channel.unwrap());
                sent.last_mut().unwrap().2.extend(names);
            }
            _ => {}
        }
    }
    sent
}

#[test]
fn forms_inside_each_other_are_sent_in_any_order() {
    const NAMES: [&str; 3] = ["outer", "middle", "inner"];
    for mode in MODES {
        for order in [
            ["outer", "middle", "inner"],
            ["outer", "inner", "middle"],
            ["middle", "outer", "inner"],
            ["middle", "inner", "outer"],
            ["inner", "outer", "middle"],
            ["inner", "middle", "outer"],
        ] {
            let mut stage = Stage::new(nested(mode, &NAMES));
            let mut open = NAMES.to_vec();
            for form in order {
                let word = format!("{form} word");
                stage.type_text(&word, "yes");
                stage.wait(2.0);
                stage.take();
                // The second press finds the form handed in.
                for _ in 0..2 {
                    stage.tap(&format!("send {form}"));
                    stage.wait(1.0);
                }
                let what = format!("{mode}, {order:?}, {form}");
                assert_eq!(
                    sent(&mut stage),
                    [(form.to_owned(), vec![word], vec![form.to_owned()])],
                    "{what}"
                );
                open.retain(|it| *it != form);
                for name in NAMES {
                    let is_open = open.contains(&name);
                    let word = format!("{name} word");
                    assert_eq!(stage.is_enabled(&word), is_open, "{what}: {name}");
                    let is_submitted = form_status(&stage, &word) == FormStatus::Submitted;
                    assert_eq!(is_submitted, !is_open, "{what}: {name}");
                }
            }
        }
    }
}

/// The outer form is gone without the answers of the child form, but a form
/// inside the child form still sends its own.
#[test]
fn a_child_form_stays_open_when_the_form_around_it_is_sent() {
    for mode in MODES {
        let inner = with(
            form(mode, vec![text("word", "text", true), save()]),
            json!({ "identifier": "inner" }),
        );
        let hand_in = button("hand in", json!({ "button_click": ["form_submit"] }));
        let child = child_form(vec![text("street", "text", false), hand_in, inner]);
        let views = vec![text("name", "text", false), child, submit()];
        let mut stage = Stage::new(form(mode, views));
        stage.wait(2.0);
        stage.tap("send");
        stage.wait(1.0);
        assert_eq!(sent(&mut stage).len(), 1, "{mode}");
        assert!(!stage.is_enabled("name"));
        assert!(stage.is_enabled("street"), "{mode}");

        stage.tap("hand in");
        stage.wait(1.0);
        assert_eq!(sent(&mut stage), [], "{mode}: a child form has no result");
        assert!(!stage.is_enabled("street"), "{mode}");

        stage.type_text("word", "yes");
        stage.wait(2.0);
        stage.tap("save");
        stage.wait(1.0);
        let result = ("inner".to_owned(), vec!["word".to_owned()], vec![]);
        assert_eq!(sent(&mut stage), [result], "{mode}");
    }
}

/// `form_enabled` could otherwise lock a form that waits for its first answer,
/// or one whose last page was reached.
#[test]
fn only_its_own_submission_switches_the_questions_of_a_form_off() {
    for behavior in [
        "form_validation",
        "form_submission",
        "pager_next",
        "pager_previous",
    ] {
        for mode in MODES {
            let questions = tour(text("name", "text", true), text("more", "text", false));
            let survey = with(
                form(mode, vec![questions, save()]),
                json!({ "form_enabled": [behavior] }),
            );
            let mut stage = Stage::new(survey);
            let what = format!("{behavior}, {mode}");
            assert!(stage.is_enabled("name"), "{what}");
            stage.tap("save");
            stage.wait(1.0);
            assert!(stage.is_enabled("name"), "{what}, sent without an answer");
            stage.type_text("name", "Ada");
            stage.tap("next");
            assert!(stage.is_enabled("more"), "{what}, last page");
            stage.type_text("more", "yes");
            stage.wait(2.0);
            stage.take();
            stage.tap("save");
            stage.wait(1.0);
            assert_eq!(
                sent(&mut stage),
                [(
                    "survey".to_owned(),
                    vec!["name".to_owned(), "more".to_owned()],
                    vec![]
                )],
                "{what}"
            );
            assert!(!stage.is_enabled("more"), "{what}, sent");
        }
    }
}

/// Pages with a button that turns them, called `next` and the name.
fn pages(name: &str, views: Vec<Value>) -> Value {
    let items = views.into_iter().enumerate();
    let items: Vec<_> = items
        .map(|(index, view)| json!({ "identifier": format!("{name} {index}"), "view": view }))
        .collect();
    let next = button(
        &format!("next {name}"),
        json!({ "button_click": ["pager_next"] }),
    );
    let back = button(
        &format!("back {name}"),
        json!({ "button_click": ["pager_previous"] }),
    );
    json!({
        "type": "pager_controller", "identifier": name,
        "view": column(vec![json!({ "type": "pager", "items": items }), next, back]),
    })
}

/// The Web SDK counts only the pages of the first pager and drops the answers
/// on all others. Here those count too, from when they were reached.
#[test]
fn a_question_counts_once_every_pager_around_it_has_reached_its_page() {
    let ask = |name: &str| text(name, "text", true);
    let inner = || pages("inner", vec![ask("c"), ask("d")]);
    let deepest = || {
        let middle = pages("middle", vec![ask("b"), inner()]);
        pages("outer", vec![ask("a"), middle])
    };
    type Steps<'a> = &'a [(&'a str, &'a [&'a str])];
    let cases: [(&str, Value, Steps); 5] = [
        (
            "a pager that is the second page",
            pages("outer", vec![ask("a"), inner()]),
            &[
                ("", &["a"]),
                ("next inner", &["a"]),
                ("next outer", &["a", "c", "d"]),
                ("back inner", &["a", "c"]),
                ("back outer", &["a"]),
            ],
        ),
        (
            "a question beside the inner pager",
            pages("outer", vec![ask("a"), column(vec![ask("b"), inner()])]),
            &[
                ("", &["a"]),
                ("next outer", &["a", "b", "c"]),
                ("next inner", &["a", "b", "c", "d"]),
            ],
        ),
        (
            "a pager on the first page",
            pages("outer", vec![inner(), ask("a")]),
            &[
                ("", &["c"]),
                ("next inner", &["c", "d"]),
                ("next outer", &["c", "d", "a"]),
            ],
        ),
        (
            "two pagers beside each other",
            column(vec![
                ask("z"),
                inner(),
                pages("other", vec![ask("a"), ask("b")]),
            ]),
            &[
                ("", &["z", "c", "a"]),
                ("next inner", &["z", "c", "d", "a"]),
                ("next other", &["z", "c", "d", "a", "b"]),
            ],
        ),
        (
            "three levels",
            deepest(),
            &[
                ("", &["a"]),
                ("next outer", &["a", "b"]),
                ("next middle", &["a", "b", "c"]),
                ("next inner", &["a", "b", "c", "d"]),
                ("back middle", &["a", "b"]),
            ],
        ),
    ];
    for (what, view, steps) in cases {
        for mode in MODES {
            // At each stop the answers so far have to be enough.
            for stop in 1..=steps.len() {
                let mut stage = Stage::new(form(mode, vec![view.clone(), submit()]));
                for (press, _) in steps[..stop].iter().filter(|it| !it.0.is_empty()) {
                    stage.tap(press);
                }
                let (press, expected) = steps[stop - 1];
                let what = format!("{what}, {mode}, {press}");
                assert_eq!(questions(&stage, "send"), expected, "{what}");
                for name in expected {
                    stage.type_text(name, "yes");
                }
                stage.wait(2.0);
                stage.take();
                stage.tap("send");
                stage.wait(1.0);
                let expected: Vec<_> = expected.iter().map(ToString::to_string).collect();
                let result = ("survey".to_owned(), expected, vec![]);
                assert_eq!(sent(&mut stage), [result], "{what}");
            }
        }
    }
}

/// Buttons that turn the pages of a tour of three at once, and back again.
fn three_pages(views: [Value; 3]) -> Value {
    let [one, two, three] = views;
    let mut tour = tour(one, two);
    let items = tour["view"]["items"][0]["view"]["items"].as_array_mut();
    items
        .unwrap()
        .push(json!({ "identifier": "three", "view": three }));
    let turns = |name: &str, commands: [&str; 2]| {
        let turns = button(name, json!({ "button_click": commands }));
        json!({ "size": { "width": "100%", "height": 20 }, "view": turns })
    };
    let views = tour["view"]["items"].as_array_mut().unwrap();
    views.push(turns("two on", ["pager_next", "pager_next"]));
    views.push(turns("there and back", ["pager_next", "pager_previous"]));
    tour
}

#[test]
fn a_page_turn_repeats_the_verdict_of_the_inputs_that_were_reached() {
    let input = |name: &str| traced(text(name, "text", false));
    let pages = || three_pages(["A", "B", "C"].map(input));
    let beside = form("on_demand", vec![pages(), input("beside"), check()]);
    let nested = form(
        "on_demand",
        vec![three_pages([
            column(vec![input("A"), check()]),
            input("B"),
            input("C"),
        ])],
    );
    let around = three_pages([
        form("on_demand", vec![input("A"), check()]),
        label("two", json!({})),
        label("three", json!({})),
    ]);
    let none = Vec::<String>::new();
    for (view, first, turns) in [
        (
            beside,
            vec!["A valid", "beside valid"],
            vec![
                ("next", vec!["A valid", "B valid"]),
                ("back", vec!["A valid"]),
                ("there and back", vec![]),
                ("two on", vec!["A valid", "B valid", "C valid"]),
                ("back", vec!["A valid", "B valid"]),
            ],
        ),
        (
            nested,
            vec!["A valid"],
            vec![("next", vec!["A valid", "B valid"])],
        ),
        (
            around,
            vec!["A valid"],
            vec![("next", vec!["A valid"]), ("back", vec!["A valid"])],
        ),
    ] {
        let mut stage = Stage::new(view);
        stage.tap("next");
        stage.tap("back");
        stage.wait(2.0);
        assert_eq!(ran(&mut stage), none, "no verdict yet");
        stage.tap_and_validate("check");
        assert_eq!(ran(&mut stage), first);
        for (tap, expected) in turns {
            stage.tap(tap);
            assert_eq!(ran(&mut stage), expected, "{tap}");
        }
        stage.wait(3.0);
        assert_eq!(ran(&mut stage), none);
    }

    let views = vec![pages(), save()];
    let mut stage = Stage::new(form("on_demand", views));
    stage.tap_and_validate("save");
    assert_eq!(ran(&mut stage), ["A valid"]);
    stage.tap("next");
    assert_eq!(ran(&mut stage), none, "the form is handed in");
}
