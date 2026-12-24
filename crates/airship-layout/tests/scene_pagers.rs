//! Pages: moving between them, their clock, gestures, branching and reports.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::environment::{Environment, LayoutDirection};
use airship_layout::report::Resolution;
use airship_layout::scene::{SceneEffect, SceneEvent, Swipe};
use serde_json::{Value, json};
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
            json!(["in_app_display", {}]),
            json!(["in_app_page_view", {
                "pager_identifier": "tour", "page_identifier": "one", "page_index": 0,
                "page_count": 2, "viewed_count": 1, "completed": false, "page_history": [],
            }]),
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
            json!(["in_app_page_view", {
                "pager_identifier": "tour", "page_identifier": "two", "page_index": 1,
                "page_count": 2, "viewed_count": 1, "completed": true, "page_history": [
                    { "page_identifier": "one", "page_index": 0, "display_time": "1.000" },
                ],
            }]),
            json!(["in_app_pager_completed", {
                "pager_identifier": "tour", "page_identifier": "two", "page_index": 1,
                "page_count": 2,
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
                "type": "button_click", "button_id": "close", "display_time": "3.750",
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

/// Asks for a pet, then shows the page for it, then the end.
fn branching() -> Value {
    let to = |rules: Value| json!({ "branching": { "next_page": { "selectors": rules } } });
    let pages = pager(vec![
        page(
            "question",
            to(json!([
                { "when_state_matches": key_equals("pet", json!("cat")), "page_id": "cats" },
                { "when_state_matches": key_equals("pet", json!("dog")), "page_id": "dogs" },
            ])),
        ),
        page("cats", to(json!([{ "page_id": "end" }]))),
        page("dogs", to(json!([{ "page_id": "end" }]))),
        page(
            "end",
            json!({ "state_actions": [
            { "type": "set", "key": "done", "value": true }
        ] }),
        ),
    ]);
    let mut view = controller(
        pages,
        vec![
            setter("cat", "pet", json!("cat")),
            setter("dog", "pet", json!("dog")),
            next(),
            back(),
        ],
    );
    view["branching"] = json!({ "pager_completions": [{
        "when_state_matches": key_equals("done", json!(true)),
        "state_actions": [{ "type": "set", "key": "thanked", "value": true }],
    }] });
    with_state(view)
}

#[test]
fn a_branching_pager_follows_the_state() {
    let mut stage = Stage::new(branching());
    let node = stage.id("pager");
    assert!(!stage.is_enabled("next"), "no answer, no next page");
    stage.tap("cat");
    assert_eq!(stage.scene.pager(node).unwrap().path, [0, 1, 3]);
    stage.tap("dog");
    assert_eq!(stage.scene.pager(node).unwrap().path, [0, 2, 3]);
    stage.take();
    stage.tap("next");
    assert_eq!(
        stage.take_reports()[1],
        json!(["in_app_page_view", {
            "pager_identifier": "tour", "page_identifier": "dogs", "page_index": 1,
            "page_count": -1, "viewed_count": 1, "completed": false,
            "page_history": [
                { "page_identifier": "question", "page_index": 0, "display_time": "0.000" },
            ],
        }])
    );
    // Pages behind the current one stay, whatever the state now says.
    stage.tap("cat");
    assert_eq!(stage.scene.pager(node).unwrap().path, [0, 2, 3]);
    stage.take();
    stage.tap("next");
    let reports = stage.take_reports();
    assert_eq!(
        reports[1..],
        [
            json!(["in_app_page_view", {
                "pager_identifier": "tour", "page_identifier": "end", "page_index": 2,
                "page_count": -1, "viewed_count": 1, "completed": false,
                "page_history": [
                    { "page_identifier": "question", "page_index": 0, "display_time": "0.000" },
                    { "page_identifier": "dogs", "page_index": 1, "display_time": "0.000" },
                ],
            }]),
            json!(["in_app_pager_completed", {
                "pager_identifier": "tour", "page_identifier": "end", "page_index": 2,
                "page_count": -1,
            }]),
        ]
    );
    assert_eq!(stage.state("next")["thanked"], json!(true));
}

#[test]
fn a_loop_in_the_branches_ends_the_path() {
    let to =
        |id: &str| json!({ "branching": { "next_page": { "selectors": [{ "page_id": id }] } } });
    let mut view = controller(
        pager(vec![
            page("one", to("two")),
            page("two", to("one")),
            page("far", to("gone")),
        ]),
        vec![next()],
    );
    view["branching"] = json!({ "pager_completions": [] });
    let mut stage = Stage::new(view);
    assert_eq!(stage.scene.pager(stage.id("pager")).unwrap().path, [0, 1]);
    stage.tap("next");
    assert!(!stage.is_enabled("next"));
}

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

#[test]
fn a_scene_that_timed_out_has_no_summary() {
    let mut stage = Stage::new(controller(pager(vec![plain("one")]), vec![]));
    stage.send(SceneEvent::DismissRequested(Resolution::TimedOut));
    assert_eq!(stage.take_report_types(), ["in_app_resolution"]);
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
