//! Pages: moving between them, their clock, gestures and reports.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::environment::{Environment, LayoutDirection};
use airship_layout::report::Resolution;
use airship_layout::scene::{SceneEffect, SceneEvent, Swipe};
use serde_json::{Value, json};
use support::form;
use support::stage::{Stage, button, column, key_equals, label, setter, with_state};

fn page(identifier: &str, extra: Value) -> Value {
    let mut page = json!({
        "identifier": identifier,
        "view": label(&format!("{identifier} text"), json!({})),
    });
    page.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    page
}

fn plain(identifier: &str) -> Value {
    page(identifier, json!({}))
}

fn controller(pager: Value, buttons: Vec<Value>) -> Value {
    let mut views = vec![pager];
    views.extend(buttons);
    json!({ "type": "pager_controller", "identifier": "tour", "view": column(views) })
}

fn pager(pages: Vec<Value>) -> Value {
    json!({ "type": "pager", "items": pages })
}

fn next() -> Value {
    button(
        "next",
        json!({ "button_click": ["pager_next"], "enabled": ["pager_next"] }),
    )
}

fn back() -> Value {
    button(
        "back",
        json!({ "button_click": ["pager_previous"], "enabled": ["pager_previous"] }),
    )
}

fn ends_after(seconds: f64) -> Value {
    json!({ "automated_actions": [
        { "identifier": "auto", "delay": seconds, "behaviors": ["pager_next_or_dismiss"] }
    ] })
}

fn page_of(stage: &Stage) -> usize {
    stage.scene.pager(stage.id("pager")).unwrap().index
}

fn swipe(stage: &mut Stage, swipe: Swipe) {
    let pager = stage.id("pager");
    stage.send(SceneEvent::PagerSwiped { pager, swipe });
}

fn dismissals(effects: &[SceneEffect]) -> usize {
    effects
        .iter()
        .filter(|it| matches!(it, SceneEffect::Dismiss { .. }))
        .count()
}

#[test]
fn buttons_move_through_the_pages_and_report_them() {
    let pages = pager(vec![plain("one"), plain("two")]);
    let mut stage = Stage::waiting(controller(pages, vec![next(), back()]));
    stage.send(SceneEvent::Displayed);
    assert_eq!(
        stage.take_reports(),
        [
            json!(["in_app_page_view", {
                "pager_identifier": "tour", "page_identifier": "one", "page_index": 0,
                "page_count": 2, "viewed_count": 1, "completed": false, "page_history": [],
            }]),
            json!(["in_app_display", {}]),
        ]
    );
    assert!(!stage.is_enabled("back"));
    assert!(stage.scene.is_shown(stage.id("one text")));
    assert!(!stage.scene.is_shown(stage.id("two text")));

    stage.wait(1.0);
    stage.tap("next");
    assert_eq!(
        stage.take_reports(),
        [
            json!(["in_app_button_tap", { "button_identifier": "next" }]),
            json!(["in_app_pager_completed", {
                "pager_identifier": "tour", "page_identifier": "two", "page_index": 1,
                "page_count": 2,
            }]),
            json!(["in_app_page_view", {
                "pager_identifier": "tour", "page_identifier": "two", "page_index": 1,
                "page_count": 2, "viewed_count": 1, "completed": true, "page_history": [
                    { "page_identifier": "one", "page_index": 0, "display_time": "1.000" },
                ],
            }]),
        ]
    );
    assert!(!stage.is_enabled("next"));
    assert!(stage.scene.is_shown(stage.id("two text")));

    stage.tap("back");
    stage.tap("next");
    let types = stage.take_report_types();
    assert!(
        !types.contains(&"in_app_pager_completed".into()),
        "only once: {types:?}"
    );
}

/// The types of the reports that `event` causes, with the pager that each names.
fn reports_with_pagers(stage: &mut Stage, event: SceneEvent) -> Vec<(String, Value)> {
    let effects = stage.scene.apply(event);
    let reports = effects.iter().filter_map(|it| match it {
        SceneEffect::Report { report, context } => {
            let pager = context.to_json().get("pager").cloned();
            Some((report.event_type().to_owned(), pager.unwrap_or_default()))
        }
        _ => None,
    });
    reports.collect()
}

#[test]
fn the_first_reports_name_the_pager_and_come_in_a_fixed_order() {
    let survey = |pages: Vec<Value>| {
        json!({
            "type": "form_controller", "identifier": "survey", "submit": "submit_event",
            "view": controller(pager(pages), vec![form::toggle("news", false)]),
        })
    };
    let one_page = [
        "in_app_pager_completed",
        "in_app_form_display",
        "in_app_display",
        "in_app_page_view",
    ];
    let two_pages = ["in_app_page_view", "in_app_form_display", "in_app_display"];
    let cases = [
        (survey(vec![plain("one")]), &one_page[..], true),
        (survey(vec![plain("one"), plain("two")]), &two_pages, false),
    ];
    for (view, order, completed) in cases {
        let reports = reports_with_pagers(&mut Stage::waiting(view), SceneEvent::Displayed);
        let types: Vec<_> = reports.iter().map(|(event_type, _)| event_type).collect();
        assert_eq!(types, order);
        for (event_type, pager) in &reports {
            let expected = json!({
                "identifier": "tour", "page_identifier": "one", "page_index": 0,
                "completed": completed, "count": 1, "page_history": [],
            });
            assert_eq!(*pager, expected, "{event_type}");
        }
    }
}

#[test]
fn a_summary_lists_the_pages_with_their_times() {
    let close = button("close", json!({ "button_click": ["dismiss"] }));
    let pages = pager(vec![plain("one"), plain("two")]);
    let mut stage = Stage::new(controller(pages, vec![next(), back(), close]));
    stage.wait(1.5);
    stage.tap("next");
    stage.wait(2.0);
    stage.tap("back");
    stage.wait(0.25);
    stage.take();
    stage.tap("close");
    assert_eq!(
        stage.take_reports(),
        [
            json!(["in_app_button_tap", { "button_identifier": "close" }]),
            json!(["in_app_resolution", { "resolution": {
                "type": "user_dismissed", "display_time": "3.750",
            } }]),
            json!(["in_app_pager_summary", {
                "pager_identifier": "tour",
                "viewed_pages": [
                    { "page_identifier": "one", "page_index": 0, "display_time": "1.500" },
                    { "page_identifier": "two", "page_index": 1, "display_time": "2.000" },
                    { "page_identifier": "one", "page_index": 0, "display_time": "0.250" },
                ],
            }]),
        ]
    );
}

#[test]
fn a_report_says_on_which_page_it_happened() {
    let mut stage = Stage::new(controller(
        pager(vec![plain("one"), plain("two")]),
        vec![next()],
    ));
    stage.wait(1.0);
    stage.take();
    stage.tap("next");
    let contexts: Vec<_> = stage
        .take()
        .into_iter()
        .filter_map(|it| match it {
            SceneEffect::Report { context, .. } => Some(Value::Object(context.to_json())),
            _ => None,
        })
        .collect();
    assert_eq!(
        contexts[0],
        json!({
            "pager": {
                "identifier": "tour", "page_identifier": "one", "page_index": 0,
                "completed": false, "count": 1, "page_history": [],
            },
        })
    );
    assert_eq!(
        contexts[1],
        json!({ "pager": {
            "identifier": "tour", "page_identifier": "two", "page_index": 1,
            "completed": true, "count": 1, "page_history": [
                { "page_identifier": "one", "page_index": 0, "display_time": "1.000" }
            ],
        } })
    );
}

#[test]
fn a_step_past_the_last_page_can_dismiss_or_start_over() {
    let pages = || pager(vec![plain("one"), plain("two")]);
    let buttons = || {
        vec![
            button("wrap", json!({ "button_click": ["pager_next_or_first"] })),
            button("done", json!({ "button_click": ["pager_next_or_dismiss"] })),
            button("end", json!({ "button_click": ["pager_end"] })),
        ]
    };
    let mut stage = Stage::new(controller(pages(), buttons()));
    stage.tap("wrap");
    stage.tap("wrap");
    assert_eq!(page_of(&stage), 0);
    stage.tap("end");
    assert_eq!(page_of(&stage), 1);
    stage.take();
    stage.tap("done");
    assert!(!stage.scene.is_open());
    assert_eq!(dismissals(&stage.effects), 1);
}

/// A tour whose `go` button runs `outcomes`. Every page but the first says when its actions run.
fn tour_that_goes(pages: usize, outcomes: Value) -> Stage {
    let ends = |name: &str| json!([{ "type": "airship_action", "actions": { name: true } }]);
    let others = (1..pages).map(|it| {
        let name = format!("p{}", it + 1);
        let started = format!("{name} started");
        let automated = json!([{ "identifier": name, "delay": 0, "outcomes": ends(&started) }]);
        let extra = json!({ "display_outcomes": ends(&name), "automated_actions": automated });
        page(&name, extra)
    });
    let pages = std::iter::once(plain("p1")).chain(others).collect();
    let go = button(
        "go",
        json!({ "event_handlers": [{ "type": "tap", "outcomes": outcomes }] }),
    );
    let mut stage = Stage::new(controller(pager(pages), vec![go]));
    stage.wait(1.0);
    stage.take();
    stage
}

fn steps(directions: &[&str]) -> Value {
    let step = |it: &&str| json!({ "type": "pager_step_navigation", "direction": it, "boundary_behavior": "ignore" });
    directions.iter().map(step).collect()
}

/// What a tap on `go` reports, as `type page`, and the actions it runs.
fn tap_go(stage: &mut Stage) -> (Vec<String>, Vec<String>) {
    stage.tap("go");
    let actions = stage
        .effects
        .iter()
        .filter_map(|it| match it {
            SceneEffect::RunActions { actions, .. } => Some(actions.keys().cloned()),
            _ => None,
        })
        .flatten()
        .collect();
    let reports = stage.take_reports();
    let named = reports.iter().filter_map(|it| {
        let page = it[1]["page_identifier"].as_str()?;
        Some(format!("{} {page}", it[0].as_str()?))
    });
    (named.collect(), actions)
}

fn pages_of_the_summary(stage: &mut Stage) -> Vec<(String, String)> {
    stage.wait(2.0);
    stage.send(SceneEvent::Gone);
    let reports = stage.take_reports();
    let summary = reports.iter().find(|it| it[0] == "in_app_pager_summary");
    let pages = summary.unwrap()[1]["viewed_pages"].as_array().unwrap();
    let text = |it: &Value| it.as_str().unwrap().to_owned();
    pages
        .iter()
        .map(|it| (text(&it["page_identifier"]), text(&it["display_time"])))
        .collect()
}

/// Played on Web SDK 2.25.2.
#[test]
fn several_steps_at_once_view_only_the_page_they_end_on() {
    let view = "in_app_page_view";
    let completed = "in_app_pager_completed";
    let cases = [
        (4, vec!["next", "next"], vec![format!("{view} p3")], "p3"),
        (
            5,
            vec!["next", "next", "next"],
            vec![format!("{view} p4")],
            "p4",
        ),
        (
            3,
            vec!["next", "next"],
            vec![format!("{completed} p3"), format!("{view} p3")],
            "p3",
        ),
        // The second step has nowhere to go.
        (
            2,
            vec!["next", "next"],
            vec![format!("{completed} p2"), format!("{view} p2")],
            "p2",
        ),
        // The last page counts as reached, though the steps went on from it.
        (
            3,
            vec!["next", "next", "previous"],
            vec![format!("{completed} p2"), format!("{view} p2")],
            "p2",
        ),
        // The user never left the page, but the tour did come to its end.
        (4, vec!["next", "previous"], vec![], "p1"),
        (
            2,
            vec!["next", "previous"],
            vec![format!("{completed} p1")],
            "p1",
        ),
    ];
    for (pages, directions, reports, end) in cases {
        let mut stage = tour_that_goes(pages, steps(&directions));
        let what = format!("{directions:?} of {pages} pages");
        let actions = match end {
            "p1" => vec![],
            _ => vec![end.to_owned(), format!("{end} started")],
        };
        assert_eq!(tap_go(&mut stage), (reports, actions), "{what}");
        let viewed = match end {
            "p1" => vec![("p1".to_owned(), "3.000".to_owned())],
            _ => vec![
                ("p1".to_owned(), "1.000".to_owned()),
                (end.to_owned(), "2.000".to_owned()),
            ],
        };
        assert_eq!(pages_of_the_summary(&mut stage), viewed, "{what}");
    }
}

/// Played on Web SDK 2.25.2.
/// A page that is left before the tap is over was viewed, but it never began.
/// Played on Web SDK 2.25.2.
#[test]
fn a_page_that_is_left_at_once_does_not_run_its_actions() {
    let act = |name: &str| json!({ "type": "airship_action", "actions": { name: true } });
    let set = json!({
        "type": "state_action", "action": { "type": "set", "key": "on", "value": true },
    });
    let next = &steps(&["next"])[0];
    for (display, tap) in [
        (vec![act("p2"), next.clone()], vec![next.clone()]),
        (vec![act("p2"), set.clone()], vec![next.clone()]),
        (vec![act("p2")], vec![next.clone(), set]),
    ] {
        let begins =
            |name: &str| json!([{ "identifier": name, "delay": 0, "outcomes": [act(name)] }]);
        let second =
            json!({ "display_outcomes": display, "automated_actions": begins("p2 began") });
        let third = json!({ "automated_actions": begins("p3 began") });
        let pages = pager(vec![
            plain("p1"),
            page("p2", second),
            page("p3", third),
            plain("p4"),
        ]);
        let on = json!({ "state_triggers": [{
            "identifier": "on", "trigger_when_state_matches": key_equals("on", json!(true)),
            "on_trigger": { "outcomes": [next] },
        }] });
        let go = button("go", json!({ "outcomes": tap }));
        let mut stage = Stage::new(with_state(controller(pages, vec![label("on", on), go])));
        let (reports, actions) = tap_go(&mut stage);
        assert_eq!(reports, ["in_app_page_view p2", "in_app_page_view p3"]);
        assert_eq!(actions, ["p2", "p3 began"]);
        assert_eq!(stage.scene.next_deadline(), None);
    }
}

/// The page where a tap runs out of steps is viewed with that tap.
#[test]
fn a_turn_with_too_many_steps_still_ends_at_once() {
    let mut outcomes = ["next", "previous"].repeat(600);
    outcomes.insert(0, "next");
    let go = button("go", json!({ "outcomes": steps(&outcomes) }));
    let pages = pager(vec![plain("p1"), plain("p2"), plain("p3"), plain("p4")]);
    let mut stage = Stage::new(controller(pages, vec![go]));
    let (reports, _) = tap_go(&mut stage);
    let [view] = &reports[..] else {
        panic!("{reports:?}");
    };
    assert!(view.starts_with("in_app_page_view"), "{view}");
    stage.wait(1.0);
    assert!(stage.take_reports().is_empty());
}

/// Whether a pager shows can depend on the state. Its second page notes that
/// it came on screen, and goes on after 3 s.
fn hideable_tour(tap: Value) -> Stage {
    let second = json!({
        "display_outcomes": [{ "type": "airship_action", "actions": { "seen": true } }],
        "automated_actions": [
            { "identifier": "auto", "delay": 3, "outcomes": steps(&["next"]) },
        ],
    });
    let mut pages = pager(vec![plain("p1"), page("p2", second), plain("p3")]);
    pages["visibility"] = json!({
        "default": true, "invert_when_state_matches": key_equals("off", json!(true)),
    });
    let views = vec![
        button("go", json!({ "outcomes": tap })),
        button("turn", json!({ "outcomes": steps(&["next"]) })),
        setter("hide", "off", json!(true)),
        setter("show", "off", json!(false)),
    ];
    Stage::new(with_state(controller(pages, views)))
}

/// Played on Web SDK 2.25.2.
#[test]
fn a_pager_that_was_switched_off_starts_its_page_anew() {
    let mut stage = hideable_tour(json!([]));
    stage.tap("turn");
    stage.wait(2.0);
    stage.tap("hide");
    stage.take_report_types();
    stage.wait(5.0);
    stage.tap("show");
    let reports = stage.take_reports();
    let views: Vec<_> = reports
        .iter()
        .filter(|it| it[0] == "in_app_page_view")
        .collect();
    assert_eq!(views.len(), 1);
    assert_eq!(views[0][1]["page_identifier"], "p2");
    assert_eq!(views[0][1]["viewed_count"], 2);
    stage.wait(2.5);
    assert_eq!(page_of(&stage), 1);
    stage.wait(0.5);
    assert_eq!(page_of(&stage), 2);
    let pages: Vec<_> = pages_of_the_summary(&mut stage)
        .into_iter()
        .map(|(page, time)| format!("{page} {time}"))
        .collect();
    assert_eq!(pages, ["p1 0.000", "p2 7.000", "p2 3.000", "p3 2.000"]);
}

/// Played on Web SDK 2.25.2.
#[test]
fn a_turn_ends_when_the_pager_is_on_screen() {
    let hide = json!({
        "type": "state_action", "action": { "type": "set", "key": "off", "value": true },
    });
    for first in [true, false] {
        let mut tap = vec![steps(&["next"])[0].clone(), steps(&["next"])[0].clone()];
        tap.insert(if first { 0 } else { 2 }, hide.clone());
        let mut stage = hideable_tour(json!(tap));
        let (reports, _) = tap_go(&mut stage);
        assert!(reports.is_empty(), "{reports:?}");
        stage.wait(1.0);
        stage.tap("show");
        let reports = stage.take_report_types();
        let seen: Vec<_> = reports
            .iter()
            .filter(|it| *it != "in_app_button_tap")
            .collect();
        assert_eq!(seen, ["in_app_pager_completed", "in_app_page_view"]);
    }
}

#[test]
fn a_step_that_closes_the_scene_leaves_the_page_before_it_unseen() {
    let mut outcomes = steps(&["next", "next"]);
    outcomes[1]["boundary_behavior"] = "dismiss".into();
    let mut stage = tour_that_goes(2, outcomes);
    stage.lingers = true;
    assert_eq!(tap_go(&mut stage), (vec![], vec![]));
    assert!(!stage.scene.is_open());
    let viewed = pages_of_the_summary(&mut stage);
    assert_eq!(viewed.len(), 1, "{viewed:?}");
}

#[test]
fn a_story_turns_its_pages_and_ends() {
    let pages = pager(vec![
        page("one", ends_after(2.0)),
        page("two", ends_after(1.0)),
    ]);
    let mut stage = Stage::new(controller(pages, vec![]));
    stage.wait(0.5);
    let position = stage.scene.pager(stage.id("pager")).unwrap();
    assert_eq!(position.progress, 0.25);
    assert_eq!(position.durations, [Some(2.0), Some(1.0)]);
    stage.wait(1.4);
    assert_eq!(page_of(&stage), 0);
    stage.take();
    stage.wait(0.1);
    assert_eq!(page_of(&stage), 1);
    assert_eq!(
        stage.take_reports()[0],
        json!(["in_app_page_action", { "action_identifier": "auto" }])
    );
    stage.wait(1.0);
    assert!(!stage.scene.is_open());
    assert!(stage.take_reports().contains(&json!(["in_app_resolution", {
        "resolution": { "type": "user_dismissed", "display_time": "3.000" }
    }])));
    stage.wait(5.0);
    assert_eq!(stage.take(), [], "nothing after the end");
}

#[test]
fn page_actions_run_in_the_order_of_their_delays() {
    let action = |name: &str, delay: f64| {
        json!({
            "identifier": name, "delay": delay, "actions": { name: true },
            "reporting_metadata": { "name": name },
        })
    };
    let first = page(
        "one",
        json!({
            "display_actions": { "shown": true },
            "automated_actions": [action("late", 2.0), action("now", 0.0), action("soon", 1.0)],
        }),
    );
    let mut stage = Stage::waiting(controller(pager(vec![first]), vec![]));
    stage.send(SceneEvent::Displayed);
    let names = |stage: &mut Stage| -> Vec<String> {
        let actions = stage.take_actions();
        actions.iter().flat_map(|it| it.keys().cloned()).collect()
    };
    assert_eq!(names(&mut stage), ["shown", "now"]);
    stage.wait(2.5);
    assert_eq!(names(&mut stage), ["soon", "late"]);
    stage.wait(2.5);
    assert_eq!(stage.take(), []);
}

/// The page around a pager begins anew too when both come back. The inner one
/// is viewed first then, and last when the scene opens. Played on Web SDK
/// 2.25.2.
#[test]
fn an_outer_pager_that_comes_back_runs_the_actions_of_its_page_again() {
    let traced = |name: &str, view: Value| {
        let act = |delay: u32| {
            let identifier = format!("{name} at {delay}");
            json!({ "identifier": identifier, "delay": delay, "actions": { identifier.clone(): true } })
        };
        json!({ "identifier": name, "view": view, "automated_actions": [act(0), act(1)] })
    };
    let tour = |name: &str, page: Value| {
        let pager = json!({ "type": "pager", "items": [page, plain("last")] });
        json!({ "type": "pager_controller", "identifier": name, "view": pager })
    };
    let inner = tour("inner", traced("in", label("text", json!({}))));
    let mut outer = tour("outer", traced("out", column(vec![inner])));
    outer["visibility"] =
        json!({ "default": true, "invert_when_state_matches": key_equals("off", json!(true)) });
    let mut stage = Stage::waiting(with_state(column(vec![
        outer,
        setter("off", "off", json!(true)),
        setter("on", "off", json!(false)),
    ])));
    let told = |stage: &mut Stage, seconds: f64| {
        stage.wait(seconds);
        let reports = stage.take_reports().into_iter();
        let names = reports.filter_map(|it| match it[0].as_str()? {
            "in_app_page_view" => Some(format!("view {}", it[1]["page_identifier"].as_str()?)),
            "in_app_page_action" => Some(it[1]["action_identifier"].as_str()?.to_owned()),
            _ => None,
        });
        names.collect::<Vec<_>>()
    };
    stage.send(SceneEvent::Displayed);
    assert_eq!(
        told(&mut stage, 0.0),
        ["view out", "view in", "out at 0", "in at 0"]
    );
    assert_eq!(told(&mut stage, 1.0), ["in at 1", "out at 1"]);
    stage.tap("off");
    assert_eq!(told(&mut stage, 1.0), Vec::<String>::new());
    stage.tap("on");
    assert_eq!(
        told(&mut stage, 0.0),
        ["view in", "view out", "in at 0", "out at 0"]
    );
    assert_eq!(told(&mut stage, 1.0), ["in at 1", "out at 1"]);
}

/// Played on Web SDK 2.25.2, with whole seconds.
#[test]
fn an_action_that_turns_the_page_leaves_the_others_of_that_moment_to_run() {
    let next = || steps(&["next"])[0].clone();
    let back = || steps(&["previous"])[0].clone();
    let act = |name: &str| json!({ "type": "airship_action", "actions": { name: true } });
    let shows = |name: &str| json!({ "display_actions": { format!("show {name}"): true } });
    // Each case: the delays and outcomes of page one, then the pages that are
    // viewed, the actions that ran and the reports about them.
    type Case = (
        Vec<(f64, Value)>,
        &'static [&'static str],
        &'static [&'static str],
        usize,
    );
    let cases: Vec<Case> = vec![
        (
            vec![(0., next()), (0., act("b"))],
            &["one", "two"],
            &["b", "show two"],
            2,
        ),
        (
            vec![(1., next()), (1., act("b"))],
            &["one", "two"],
            &["b", "show two"],
            2,
        ),
        (
            vec![(0., act("a")), (0., next())],
            &["one", "two"],
            &["a", "show two"],
            2,
        ),
        (
            vec![(0., next()), (0., next())],
            &["one", "three"],
            &["show three"],
            2,
        ),
        (
            vec![(0., next()), (0., back()), (0., act("c"))],
            &["one"],
            &["c"],
            3,
        ),
        (
            vec![(0., next()), (1., act("late"))],
            &["one", "two"],
            &["show two"],
            1,
        ),
        (
            vec![(1., next()), (2., act("late"))],
            &["one", "two"],
            &["show two"],
            1,
        ),
    ];
    for (actions, viewed, ran, reports) in cases {
        let actions: Vec<_> = actions
            .into_iter()
            .enumerate()
            .map(|(at, (delay, it))| json!({ "identifier": format!("{at}"), "delay": delay, "outcomes": [it] }))
            .collect();
        let pages = vec![
            page("one", json!({ "automated_actions": actions })),
            page("two", shows("two")),
            page("three", shows("three")),
        ];
        let mut stage = Stage::waiting(controller(pager(pages), vec![]));
        stage.send(SceneEvent::Displayed);
        // One late tick, as after a minute in the background.
        stage.wait(5.0);
        let effects = stage.take();
        let pages_of_actions = effects.iter().filter_map(|it| match it {
            SceneEffect::Report { report, context }
                if report.event_type() == "in_app_page_action" =>
            {
                Some(context.pager.as_ref()?.page_identifier.clone())
            }
            _ => None,
        });
        assert!(
            pages_of_actions.into_iter().all(|it| it == "one"),
            "{actions:?}"
        );
        stage.effects = effects.clone();
        let told = stage.take_reports();
        let about = |kind: &str| {
            let told = told.iter().filter(|it| it[0] == kind);
            told.map(|it| it[1].clone()).collect::<Vec<_>>()
        };
        let views = about("in_app_page_view");
        let views: Vec<_> = views
            .iter()
            .map(|it| it["page_identifier"].as_str().unwrap())
            .collect();
        assert_eq!(views, viewed, "{actions:?}");
        assert_eq!(about("in_app_page_action").len(), reports, "{actions:?}");
        stage.effects = effects;
        let names = stage.take_actions();
        let names: Vec<_> = names.iter().flat_map(|it| it.keys().cloned()).collect();
        assert_eq!(names, ran, "{actions:?}");
    }
}

#[test]
fn a_page_action_that_closes_the_scene_leaves_the_others_of_that_moment_to_run() {
    let automated = json!([
        { "identifier": "bye", "delay": 0, "outcomes": [{ "type": "dismiss" }] },
        { "identifier": "too", "delay": 0, "actions": { "too": true } },
        { "identifier": "late", "delay": 1, "actions": { "late": true } },
    ]);
    let first = page("one", json!({ "automated_actions": automated }));
    let mut stage = Stage::waiting(controller(pager(vec![first]), vec![]));
    stage.lingers = true;
    stage.send(SceneEvent::Displayed);
    let actions = Value::from(stage.take_actions());
    assert_eq!(actions, json!([{ "too": true }]));
}

#[test]
fn a_paused_story_stands_still() {
    let toggle = button("pause", json!({ "button_click": ["pager_toggle_pause"] }));
    let hint = json!({ "visibility": { "default": false, "invert_when_state_matches": {
        "scope": ["$pagers", "current"], "key": "paused", "value": { "equals": true },
    } } });
    let pages = pager(vec![page("one", ends_after(1.0)), plain("two")]);
    let mut stage = Stage::new(controller(pages, vec![toggle, label("on hold", hint)]));
    stage.wait(0.5);
    stage.tap("pause");
    assert!(stage.scene.pager(stage.id("pager")).unwrap().is_paused);
    assert!(stage.is_visible("on hold"));
    stage.wait(10.0);
    assert_eq!(page_of(&stage), 0);
    stage.tap("pause");
    stage.wait(0.5);
    assert_eq!(page_of(&stage), 1);
}

#[test]
fn the_clock_of_a_page_waits_for_its_media() {
    let mut first = page("one", ends_after(1.0));
    first["view"] = json!({
        "type": "media", "identifier": "clip", "media_type": "video",
        "url": "https://example.com/clip.mp4", "media_fit": "center_inside",
    });
    let mut stage = Stage::new(controller(pager(vec![first, plain("two")]), vec![]));
    let clip = stage.id("clip");
    stage.send(SceneEvent::MediaLoading(clip));
    stage.wait(5.0);
    assert_eq!(page_of(&stage), 0);
    stage.send(SceneEvent::MediaReady(clip));
    stage.wait(1.0);
    assert_eq!(page_of(&stage), 1);
}

#[test]
fn a_page_still_waits_for_its_media_after_a_detour() {
    let mut first = page("one", ends_after(1.0));
    first["view"] = json!({
        "type": "media", "identifier": "clip", "media_type": "video",
        "url": "https://example.com/clip.mp4", "media_fit": "center_inside",
    });
    let mut stage = Stage::new(controller(pager(vec![first, plain("two")]), vec![]));
    let clip = stage.id("clip");
    stage.send(SceneEvent::MediaLoading(clip));
    swipe(&mut stage, Swipe::Left);
    swipe(&mut stage, Swipe::Right);
    stage.wait(5.0);
    assert_eq!(page_of(&stage), 0);

    swipe(&mut stage, Swipe::Left);
    stage.send(SceneEvent::MediaReady(clip));
    swipe(&mut stage, Swipe::Right);
    stage.wait(1.0);
    assert_eq!(page_of(&stage), 1, "ready while another page showed");
}

#[test]
fn media_of_another_page_does_not_hold_this_one() {
    let mut last = plain("two");
    last["view"] = json!({
        "type": "media", "identifier": "clip", "media_type": "video",
        "url": "https://example.com/clip.mp4", "media_fit": "center_inside",
    });
    let pages = pager(vec![page("one", ends_after(1.0)), last]);
    let mut stage = Stage::new(controller(pages, vec![]));
    stage.send(SceneEvent::MediaLoading(stage.id("clip")));
    stage.wait(1.0);
    assert_eq!(page_of(&stage), 1);
}

#[test]
fn a_swipe_turns_the_page_and_is_reported() {
    let mut stage = Stage::new(controller(pager(vec![plain("one"), plain("two")]), vec![]));
    swipe(&mut stage, Swipe::Right);
    assert_eq!(stage.take(), [], "nothing before the first page");
    swipe(&mut stage, Swipe::Left);
    assert_eq!(
        stage.take_reports()[0],
        json!(["in_app_page_swipe", {
            "pager_identifier": "tour",
            "from_page_index": 0, "from_page_identifier": "one",
            "to_page_index": 1, "to_page_identifier": "two",
        }])
    );
    assert_eq!(page_of(&stage), 1);
}

#[test]
fn swipes_mirror_when_text_runs_right_to_left() {
    let mut stage = Stage::new(controller(pager(vec![plain("one"), plain("two")]), vec![]));
    stage.send(SceneEvent::EnvironmentChanged(Environment {
        direction: LayoutDirection::RightToLeft,
        ..Environment::default()
    }));
    swipe(&mut stage, Swipe::Left);
    assert_eq!(page_of(&stage), 0);
    swipe(&mut stage, Swipe::Right);
    assert_eq!(page_of(&stage), 1);
}

#[test]
fn swiping_can_be_switched_off_by_state() {
    let mut pages = pager(vec![plain("one"), plain("two")]);
    pages["disable_swipe_when"] =
        json!([{ "when_state_matches": key_equals("locked", json!(true)) }]);
    let mut stage = Stage::new(with_state(controller(
        pages,
        vec![setter("lock", "locked", json!(true))],
    )));
    let node = stage.id("pager");
    assert!(stage.scene.can_swipe(node));
    stage.tap("lock");
    assert!(!stage.scene.can_swipe(node));
    swipe(&mut stage, Swipe::Left);
    assert_eq!(page_of(&stage), 0);
}

fn gesture(identifier: &str, extra: Value) -> Value {
    let mut gesture = json!({ "identifier": identifier });
    gesture
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    gesture
}

#[test]
fn taps_on_a_pager_go_by_the_nearest_edge() {
    let tap = |location: &str| {
        gesture(
            location,
            json!({ "type": "tap", "location": location, "behavior": { "behaviors": [] } }),
        )
    };
    let mut pages = pager(vec![plain("one")]);
    pages["gestures"] = json!([tap("top"), tap("start"), tap("right"), tap("any")]);
    let mut stage = Stage::new(controller(pages, vec![]));
    let node = stage.id("pager");
    let mut tapped = |x: f64, y: f64| -> Vec<Value> {
        stage.send(SceneEvent::PagerTapped { pager: node, x, y });
        let reports = stage.take_reports();
        reports
            .iter()
            .map(|it| it[1]["gesture_identifier"].clone())
            .collect()
    };
    assert_eq!(tapped(0.5, 0.5), ["any"]);
    assert_eq!(tapped(0.1, 0.5), ["start", "any"]);
    assert_eq!(tapped(0.95, 0.9), ["right", "any"]);
    assert_eq!(tapped(0.2, 0.1), ["top", "any"]);
    assert_eq!(tapped(0.5, 0.9), ["any"]);
}

#[test]
fn vertical_swipes_and_holds_run_gestures() {
    let mut pages = pager(vec![plain("one")]);
    pages["gestures"] = json!([
        gesture(
            "hold",
            json!({
                "type": "hold",
                "press_behavior": { "behaviors": ["pager_pause"] },
                "release_behavior": { "behaviors": ["pager_resume"] },
            })
        ),
        gesture(
            "close",
            json!({
                "type": "swipe", "direction": "down",
                "outcomes": [{ "type": "dismiss" }],
                "reporting_metadata": { "a": 1 },
            })
        ),
    ]);
    let mut stage = Stage::new(controller(pages, vec![]));
    let node = stage.id("pager");
    stage.send(SceneEvent::PagerHeld {
        pager: node,
        is_pressed: true,
    });
    assert!(stage.scene.pager(node).unwrap().is_paused);
    assert_eq!(stage.take(), [], "a hold is reported on release");
    stage.send(SceneEvent::PagerHeld {
        pager: node,
        is_pressed: false,
    });
    assert!(!stage.scene.pager(node).unwrap().is_paused);
    assert_eq!(
        stage.take_reports(),
        [json!(["in_app_gesture", { "gesture_identifier": "hold" }])]
    );
    swipe(&mut stage, Swipe::Up);
    assert!(stage.scene.is_open());
    swipe(&mut stage, Swipe::Down);
    assert!(!stage.scene.is_open());
    assert_eq!(
        stage.take_reports()[0],
        json!(["in_app_gesture", {
            "gesture_identifier": "close", "reporting_metadata": { "a": 1 }
        }])
    );
}

/// The host has taken the pointer for something else.
#[test]
fn a_story_goes_on_without_the_release_of_its_hold() {
    let mut pages = pager(vec![page("one", ends_after(2.0)), plain("two")]);
    pages["gestures"] = json!([gesture(
        "hold",
        json!({
            "type": "hold",
            "press_behavior": { "behaviors": ["pager_pause"] },
            "release_behavior": { "behaviors": ["pager_resume", "dismiss"] },
        })
    )]);
    let mut stage = Stage::new(controller(pages, vec![]));
    let node = stage.id("pager");
    stage.send(SceneEvent::PagerHeld {
        pager: node,
        is_pressed: true,
    });
    stage.wait(5.0);
    assert_eq!(page_of(&stage), 0);
    stage.take();
    stage.send(SceneEvent::PagerResumed(node));
    assert_eq!(stage.take(), []);
    stage.wait(2.0);
    assert_eq!(page_of(&stage), 1);
    assert!(stage.scene.is_open());
}

/// Each sets a value and closes the scene. Both count, and what waits for both values runs once.
#[test]
fn events_of_one_press_count_together() {
    let tap = |key: &str| {
        gesture(
            key,
            json!({ "type": "swipe", "direction": key, "outcomes": [
                { "type": "state_action", "action": { "type": "set", "key": key, "value": true } },
                { "type": "dismiss" },
            ] }),
        )
    };
    let equals = |key: &str| json!({ "scope": [key], "value": { "equals": true } });
    let mut pages = pager(vec![plain("one")]);
    pages["gestures"] = json!([tap("up"), tap("down")]);
    let mut view = controller(pages, vec![]);
    view["state_triggers"] = json!([{
        "identifier": "both",
        "trigger_when_state_matches": { "and": [equals("up"), equals("down")] },
        "on_trigger": { "outcomes": [{ "type": "airship_action", "actions": { "a": 1 } }] },
    }]);
    let mut stage = Stage::new(with_state(view));
    stage.take();
    let pager = stage.id("pager");
    let swiped = [Swipe::Up, Swipe::Down].map(|swipe| SceneEvent::PagerSwiped { pager, swipe });
    let effects = stage.scene.apply_all(swiped);
    let happened: Vec<_> = effects
        .iter()
        .filter_map(|it| match it {
            SceneEffect::Report { report, .. } if report.event_type() == "in_app_gesture" => report
                .body()["gesture_identifier"]
                .as_str()
                .map(str::to_owned),
            SceneEffect::RunActions { .. } => Some("actions".to_owned()),
            SceneEffect::Dismiss { .. } => Some("end".to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(happened, ["up", "down", "end", "actions"]);
}

/// Asks for a pet, then shows the page for it, then the end.
#[test]
fn a_page_offers_commands_to_assistive_technology() {
    let first = page(
        "one",
        json!({ "accessibility_actions": [
        { "type": "default", "content_description": "Skip", "behaviors": ["pager_next"] },
    ] }),
    );
    let mut stage = Stage::new(controller(pager(vec![first, plain("two")]), vec![]));
    let node = stage.id("pager");
    stage.send(SceneEvent::PageAccessibilityAction {
        pager: node,
        index: 7,
    });
    assert_eq!(page_of(&stage), 0);
    stage.send(SceneEvent::PageAccessibilityAction {
        pager: node,
        index: 0,
    });
    assert_eq!(page_of(&stage), 1);
}

/// Measured in the Web SDK 2.25.2, for a banner whose time ran out too.
#[test]
fn however_a_scene_ends_it_reports_a_dismissal_and_a_summary() {
    let close = |behavior| button("close", json!({ "button_click": [behavior] }));
    let tapped = |stage: &mut Stage| stage.tap("close");
    let asked =
        |resolution| move |stage: &mut Stage| stage.send(SceneEvent::DismissRequested(resolution));
    type End = Box<dyn FnOnce(&mut Stage)>;
    let ends: Vec<(&str, Value, End)> = vec![
        ("dismiss", close("dismiss"), Box::new(tapped)),
        ("cancel", close("cancel"), Box::new(tapped)),
        (
            "past the last page",
            close("pager_next_or_dismiss"),
            Box::new(tapped),
        ),
        (
            "Escape",
            close("dismiss"),
            Box::new(asked(Resolution::UserDismissed)),
        ),
        (
            "time",
            close("dismiss"),
            Box::new(asked(Resolution::TimedOut)),
        ),
    ];
    for (name, button, end) in ends {
        let mut stage = Stage::new(controller(pager(vec![plain("one")]), vec![button]));
        stage.wait(1.5);
        end(&mut stage);
        let mut reports = stage.take_reports();
        reports.retain(|it| it[0] != "in_app_button_tap");
        assert_eq!(
            reports,
            [
                json!(["in_app_resolution", { "resolution": {
                    "type": "user_dismissed", "display_time": "1.500",
                } }]),
                json!(["in_app_pager_summary", {
                    "pager_identifier": "tour",
                    "viewed_pages": [
                        { "page_identifier": "one", "page_index": 0, "display_time": "1.500" },
                    ],
                }]),
            ],
            "{name}"
        );
    }
}

/// The Web SDK 2.25.2 sends the page view 18 to 35 ms after such a click, and
/// the end after 304 ms.
#[test]
fn a_page_turned_by_the_button_that_dismisses_is_still_viewed() {
    let both = button("both", json!({ "button_click": ["pager_next", "dismiss"] }));
    let mut stage = Stage::new(controller(
        pager(vec![plain("one"), plain("two")]),
        vec![both],
    ));
    stage.lingers = true;
    stage.wait(0.7);
    stage.tap("both");
    assert_eq!(
        stage.take_report_types(),
        [
            "in_app_button_tap",
            "in_app_pager_completed",
            "in_app_page_view"
        ]
    );
    stage.wait(0.3);
    let reports = reports_with_pagers(&mut stage, SceneEvent::Gone);
    let types: Vec<_> = reports.iter().map(|(event_type, _)| event_type).collect();
    assert_eq!(types, ["in_app_resolution", "in_app_pager_summary"]);
    for (event_type, pager) in &reports {
        assert_eq!(pager["page_identifier"], "two", "{event_type}");
    }
}

/// Played on Web SDK 2.25.2.
#[test]
fn a_page_turned_after_the_dismissal_is_still_viewed() {
    let mut pages = controller(
        pager(vec![plain("one"), plain("two"), plain("three")]),
        vec![setter("go", "x", json!(1))],
    );
    pages["state_triggers"] = json!([{
        "identifier": "leave",
        "trigger_when_state_matches": key_equals("x", json!(1)),
        "on_trigger": { "outcomes": [
            { "type": "dismiss" },
            { "type": "pager_step_navigation", "direction": "next" },
        ] },
    }]);
    let mut stage = Stage::new(with_state(pages));
    stage.lingers = true;
    stage.tap("go");
    stage.send(SceneEvent::Gone);
    let reports = stage.take_reports();
    let types: Vec<_> = reports.iter().map(|it| it[0].as_str().unwrap()).collect();
    assert_eq!(
        types,
        [
            "in_app_button_tap",
            "in_app_page_view",
            "in_app_resolution",
            "in_app_pager_summary",
        ]
    );
    assert_eq!(reports[1][1]["page_identifier"], "two");
    assert_eq!(
        reports[3][1]["viewed_pages"].as_array().unwrap().len(),
        2,
        "both pages are in the summary"
    );
}

fn step(direction: &str, boundary: &str) -> Value {
    json!({
        "type": "pager_step_navigation",
        "direction": direction,
        "boundary_behavior": boundary,
    })
}

/// What happens as a scene with three pages comes on screen: the pages that
/// are viewed, the display and the end.
fn opening(view: Value) -> String {
    opening_of(with_state(view))
}

fn opening_of(view: Value) -> String {
    let mut stage = Stage::waiting(view);
    stage.send(SceneEvent::Displayed);
    let told = stage.take_reports().into_iter().map(|it| {
        let kind = it[0].as_str().unwrap().trim_start_matches("in_app_");
        match it[1]["page_identifier"].as_str() {
            Some(page) if kind == "page_view" => page.to_owned(),
            _ => kind.to_owned(),
        }
    });
    told.collect::<Vec<_>>().join(" ")
}

fn fires_at_open(command: Value) -> Value {
    json!([{
        "identifier": "at open",
        "trigger_when_state_matches": { "not": key_equals("x", json!(1)) },
        "on_trigger": { "outcomes": [
            { "type": "state_action", "action": { "type": "set", "key": "x", "value": 1 } },
            command,
        ] },
    }])
}

fn follows_at_open(command: Value) -> Value {
    json!([
        {
            "identifier": "first",
            "trigger_when_state_matches": { "not": key_equals("x", json!(1)) },
            "on_trigger": { "state_actions": [{ "type": "set", "key": "x", "value": 1 }] },
        },
        {
            "identifier": "second",
            "trigger_when_state_matches": key_equals("x", json!(1)),
            "on_trigger": { "outcomes": [command] },
        },
    ])
}

/// Played on Web SDK 2.25.2. There a trigger that stands before the pager comes
/// before the pager is ready.
#[test]
fn a_trigger_that_matches_at_open_turns_the_page_only_from_some_places() {
    let next = || step("next", "ignore");
    let or_dismiss = || step("next", "dismiss");
    let end = || json!({ "type": "pager_jump_navigation", "page": "end" });
    let before = |triggers: Value| {
        let mut view = controller(
            label("words", json!({ "state_triggers": triggers })),
            vec![],
        );
        let pages = pager(vec![plain("one"), plain("two"), plain("three")]);
        view["view"] = column(vec![view["view"].take(), pages]);
        view
    };
    let after = |triggers: Value| {
        controller(
            pager(vec![plain("one"), plain("two"), plain("three")]),
            vec![label("words", json!({ "state_triggers": triggers }))],
        )
    };
    let around = |triggers: Value| {
        let mut view = after(json!([]));
        view["view"]["state_triggers"] = triggers;
        view
    };
    let inside = |triggers: Value| {
        let mut first = plain("one");
        first["view"]["state_triggers"] = triggers;
        controller(pager(vec![first, plain("two"), plain("three")]), vec![])
    };
    let closes = "one display resolution pager_summary";
    let cases = [
        ("before", before(fires_at_open(next())), "one display"),
        (
            "before, wrapping",
            before(fires_at_open(step("next", "wrap"))),
            "one display",
        ),
        (
            "before, to the end",
            before(fires_at_open(end())),
            "one display",
        ),
        (
            "before, closing",
            before(fires_at_open(or_dismiss())),
            closes,
        ),
        (
            "before, set off by another",
            before(follows_at_open(next())),
            "one display two",
        ),
        (
            "before, closing, set off by another",
            before(follows_at_open(or_dismiss())),
            "one display two",
        ),
        ("after", after(fires_at_open(next())), "two display"),
        (
            "after, to the end",
            after(fires_at_open(end())),
            "pager_completed display three",
        ),
        ("after, closing", after(fires_at_open(or_dismiss())), closes),
        ("around", around(fires_at_open(next())), "two display"),
        (
            "in the first page",
            inside(fires_at_open(next())),
            "one display two",
        ),
        (
            "in the first page, closing",
            inside(fires_at_open(or_dismiss())),
            "one display two",
        ),
    ];
    for (place, view, told) in cases {
        assert_eq!(opening(view), told, "{place}");
    }
}

/// Played on Web SDK 2.25.2. The triggers look at the state for the first time before it has the
/// values of the controller.
#[test]
fn a_trigger_that_waits_for_an_initial_value_turns_the_page_from_everywhere() {
    let on = |when: Value| {
        json!([{
            "identifier": "at open",
            "trigger_when_state_matches": when,
            "on_trigger": { "outcomes": [step("next", "ignore")] },
        }])
    };
    let empty = || on(json!({ "key": "k", "value": { "is_present": false } }));
    let value = || on(key_equals("k", json!("A")));
    let label = |triggers: Value| label("words", json!({ "state_triggers": triggers }));
    let pages = || pager(vec![plain("one"), plain("two"), plain("three")]);
    let around = |triggers: Value| {
        let mut view = column(vec![pages()]);
        view["state_triggers"] = triggers;
        view
    };
    for (place, view, told) in [
        (
            "empty, before",
            column(vec![label(empty()), pages()]),
            "one display",
        ),
        (
            "empty, after",
            column(vec![pages(), label(empty())]),
            "two display",
        ),
        ("empty, around", around(empty()), "two display"),
        (
            "value, before",
            column(vec![label(value()), pages()]),
            "one display two",
        ),
        (
            "value, after",
            column(vec![pages(), label(value())]),
            "one display two",
        ),
        ("value, around", around(value()), "one display two"),
    ] {
        let mut whole = controller(pages(), vec![]);
        whole["view"] = view;
        let mut whole = with_state(whole);
        whole["initial_state"] = json!({ "k": "A" });
        assert_eq!(opening_of(whole), told, "{place}");
    }
}

/// Played on Web SDK 2.25.2.
#[test]
fn a_trigger_before_the_pager_does_not_pause_it_at_open() {
    let pause = json!({ "type": "pager_playback", "command": "pause" });
    let mut view = controller(
        label("words", json!({ "state_triggers": fires_at_open(pause) })),
        vec![],
    );
    let pages = pager(vec![page("one", ends_after(1.0)), plain("two")]);
    view["view"] = column(vec![view["view"].take(), pages]);
    let mut stage = Stage::new(with_state(view));
    stage.wait(1.0);
    assert_eq!(page_of(&stage), 1);
}

/// What the first page does by itself is not held back.
#[test]
fn the_first_page_can_turn_itself_at_open() {
    let itself = json!({ "display_outcomes": [step("next", "ignore")] });
    let view = controller(
        pager(vec![page("one", itself), plain("two"), plain("three")]),
        vec![],
    );
    assert_eq!(opening(view), "one two display");
}

/// Played on Web SDK 2.25.2, which looks at the boundary only on the way on.
#[test]
fn a_step_back_from_the_first_page_does_nothing() {
    for boundary in ["ignore", "dismiss", "wrap"] {
        let back = button("back", json!({ "outcomes": [step("previous", boundary)] }));
        let mut stage = Stage::new(controller(
            pager(vec![plain("one"), plain("two")]),
            vec![back],
        ));
        stage.tap("back");
        assert!(stage.scene.is_open(), "{boundary}");
        assert_eq!(page_of(&stage), 0, "{boundary}");
    }
}

/// Played on Web SDK 2.25.2. An automated action takes fewer keys than a
/// button does.
#[test]
fn an_automated_action_does_what_the_keys_say_that_the_web_reads() {
    let state = json!([{ "type": "set", "key": "x", "value": 1 }]);
    let share = json!({ "share": "x" });
    let cases = [
        (json!({ "behaviors": ["pager_next"] }), (1, 0)),
        (json!({ "button_click": ["pager_next"] }), (0, 0)),
        (json!({ "actions": [share, share] }), (0, 2)),
        (json!({ "actions": share }), (0, 1)),
        (json!({ "state_actions": state }), (0, 0)),
        (
            json!({ "state_actions": state, "actions": [share], "behaviors": ["pager_next"] }),
            (1, 1),
        ),
        (
            json!({ "outcomes": [step("next", "ignore")], "actions": [share] }),
            (1, 0),
        ),
        (
            json!({ "outcomes": [], "actions": [share], "behaviors": ["pager_next"] }),
            (0, 0),
        ),
    ];
    for (keys, (page_index, actions)) in cases {
        let mut auto = json!({
            "identifier": "auto",
            "delay": 1,
            "reporting_metadata": { "note": "timed" },
        });
        let more = keys.as_object().unwrap().clone();
        auto.as_object_mut().unwrap().extend(more);
        let first = page("one", json!({ "automated_actions": [auto] }));
        let pages = controller(pager(vec![first, plain("two"), plain("three")]), vec![]);
        let mut stage = Stage::new(with_state(pages));
        stage.wait(1.0);
        assert_eq!(page_of(&stage), page_index, "{keys}");
        assert_eq!(stage.state("pager").get("x"), None, "{keys}");
        let effects = stage.take();
        let ran = effects.iter().find_map(|it| match it {
            SceneEffect::Report { report, .. } => Some(support::stage::reported(report)),
            _ => None,
        });
        assert_eq!(
            ran.unwrap(),
            json!(["in_app_page_action", {
                "action_identifier": "auto",
                "reporting_metadata": { "note": "timed" },
            }])
        );
        let run = effects
            .iter()
            .filter(|it| matches!(it, SceneEffect::RunActions { .. }));
        assert_eq!(run.count(), actions, "{keys}");
    }
}

/// Of the keys of a button the Web SDK reads only `behaviors` and `actions` in a gesture.
#[test]
fn a_gesture_does_what_the_keys_say_that_the_web_reads() {
    let share = json!({ "share": "x" });
    let state = json!([{ "type": "set", "key": "x", "value": 1 }]);
    let cases = [
        (json!({ "behaviors": ["pager_next"] }), (1, 0)),
        (json!({ "actions": [share, share] }), (0, 2)),
        (json!({ "button_click": ["pager_next"] }), (0, 0)),
        (json!({ "state_actions": state }), (0, 0)),
        (json!({ "outcomes": [step("next", "ignore")] }), (0, 0)),
        (
            json!({
                "button_click": ["dismiss"], "state_actions": state, "outcomes": [],
                "actions": [share], "behaviors": ["pager_next"],
            }),
            (1, 1),
        ),
        (json!("pager_next"), (0, 0)),
    ];
    for (behavior, expected) in &cases {
        for (keys, on) in [
            (json!({ "type": "tap", "location": "any" }), "behavior"),
            (json!({ "type": "swipe", "direction": "up" }), "behavior"),
            (json!({ "type": "hold" }), "press_behavior"),
            (json!({ "type": "hold" }), "release_behavior"),
        ] {
            let mut gesture = gesture("it", keys);
            gesture[on] = behavior.clone();
            let mut pages = pager(vec![plain("one"), plain("two")]);
            pages["gestures"] = json!([gesture]);
            let mut stage = Stage::new(with_state(controller(pages, vec![])));
            let pager = stage.id("pager");
            stage.take();
            for is_pressed in [true, false] {
                stage.send(SceneEvent::PagerHeld { pager, is_pressed });
            }
            swipe(&mut stage, Swipe::Up);
            let (x, y) = (0.5, 0.5);
            stage.send(SceneEvent::PagerTapped { pager, x, y });
            let effects = stage.take();
            let run = effects
                .iter()
                .filter(|it| matches!(it, SceneEffect::RunActions { .. }));
            assert_eq!((page_of(&stage), run.count()), *expected, "{gesture}");
            assert_eq!(dismissals(&effects), 0, "{gesture}");
            assert_eq!(stage.state("pager").get("x"), None, "{gesture}");
        }
    }
}

#[test]
fn an_indicator_reads_the_position_of_its_pager() {
    let mut view = controller(pager(vec![plain("one"), plain("two")]), vec![next()]);
    let binding = json!({ "shapes": [] });
    view["view"]["items"].as_array_mut().unwrap().push(json!({
        "size": { "width": "100%", "height": 20 },
        "view": {
            "type": "pager_indicator",
            "bindings": { "selected": binding, "unselected": binding },
            "spacing": 4,
        },
    }));
    let mut stage = Stage::new(view);
    let mut indicator = None;
    stage.scene.layout().view.walk(&mut |it| {
        if matches!(it.kind, airship_layout::model::ViewKind::PagerIndicator(_)) {
            indicator = Some(it.id);
        }
    });
    stage.tap("next");
    let position = stage.scene.pager(indicator.unwrap()).unwrap();
    assert_eq!((position.index, position.page), (1, 1));
}

/// The Web SDK switches it off, also when the pager is right beside it.
#[test]
fn a_button_outside_every_pager_has_no_page_to_go_to() {
    let tour = controller(pager(vec![plain("one"), plain("two")]), vec![]);
    let of_a_form = button(
        "sender",
        json!({ "enabled": ["form_validation", "form_submission"] }),
    );
    let mut stage = Stage::new(column(vec![next(), back(), of_a_form, tour]));
    assert!(!stage.is_enabled("next"));
    assert!(!stage.is_enabled("back"));
    assert!(stage.is_enabled("sender"), "no form holds it back");
    stage.tap("next");
    assert_eq!(stage.take_report_types(), Vec::<String>::new());
}
