//! What pagers share that have the same identifier, or none. The rules are
//! those that the Web SDK 2.25.2 was seen to follow.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::model::{NodeId, ViewKind};
use airship_layout::scene::{PagerPosition, SceneEffect, SceneEvent, Swipe};
use serde_json::{Value, json};
use support::form::{ran, with};
use support::stage::{Stage, button, column, key_equals, label, setter, with_state};

/// A page that tells when it is shown, starts, and has been there for a second.
fn page(name: &str) -> Value {
    let trace = |what: &str| json!({ "ran": format!("{what} {name}") });
    json!({
        "identifier": name,
        "view": label(&format!("{name} text"), json!({})),
        "display_actions": trace("show"),
        "automated_actions": [
            { "identifier": format!("start {name}"), "delay": 0, "actions": [trace("start")] },
            { "identifier": format!("late {name}"), "delay": 1, "actions": [trace("late")] },
        ],
    })
}

/// A pager whose pages and buttons begin with `letter`.
fn tour(identifier: &str, letter: &str, pages: Vec<Value>) -> Value {
    let turn = |name: &str, command: &str| {
        let more = json!({ "button_click": [command], "enabled": [command] });
        button(&format!("{name} {letter}"), more)
    };
    let pager = json!({ "type": "pager", "items": pages });
    let views = vec![
        pager,
        turn("next", "pager_next"),
        turn("back", "pager_previous"),
    ];
    json!({ "type": "pager_controller", "identifier": identifier, "view": column(views) })
}

fn pages(letter: &str, count: usize) -> Vec<Value> {
    let numbers = 1..=count;
    numbers.map(|it| page(&format!("{letter}{it}"))).collect()
}

fn two_tours(a: usize, b: usize) -> Value {
    let a = tour("one", "A", pages("A", a));
    column(vec![a, tour("one", "B", pages("B", b))])
}

/// `view`, and buttons that switch the second of the two off and on.
fn with_switch(a: Value, b: Value) -> Value {
    switched(vec![a, switchable(b)])
}

fn switchable(view: Value) -> Value {
    let is_off =
        json!({ "default": true, "invert_when_state_matches": key_equals("off", json!(true)) });
    with(view, json!({ "visibility": is_off }))
}

fn switched(views: Vec<Value>) -> Value {
    with_state(column(vec![
        column(views),
        setter("off", "off", json!(true)),
        setter("on", "off", json!(false)),
    ]))
}

/// The pager whose pages begin with `letter`.
fn pager(stage: &Stage, letter: &str) -> NodeId {
    let mut found = None;
    stage.scene.layout().view.walk(&mut |it| {
        if let ViewKind::Pager(pager) = &it.kind
            && pager.items[0].identifier.starts_with(letter)
        {
            found = Some(it.id);
        }
    });
    found.unwrap()
}

fn position(stage: &Stage, letter: &str) -> PagerPosition {
    stage.scene.pager(pager(stage, letter)).unwrap()
}

fn history(of: &Value) -> String {
    let pages = of.as_array().unwrap().iter();
    let names: Vec<_> = pages
        .map(|it| it["page_identifier"].as_str().unwrap())
        .collect();
    names.join(">")
}

/// The views and completions since the last look, as page, place, times seen
/// and the pages before.
fn views(stage: &mut Stage) -> Vec<String> {
    let reports = stage.take_reports().into_iter();
    let tell = |it: Value| {
        let (kind, body) = (it[0].as_str()?, &it[1]);
        let page = body["page_identifier"].as_str().unwrap_or_default();
        let place = format!("{}/{}", body["page_index"], body["page_count"]);
        match kind {
            "in_app_page_view" => Some(format!(
                "{page} {place} x{}{} after {}",
                body["viewed_count"],
                if body["completed"] == json!(true) {
                    " done"
                } else {
                    ""
                },
                history(&body["page_history"]),
            )),
            "in_app_pager_completed" => Some(format!("completed {page} {place}")),
            "in_app_pager_summary" => Some(format!("summary {}", history(&body["viewed_pages"]))),
            _ => None,
        }
    };
    reports.filter_map(tell).collect()
}

/// `view` without its identifier.
fn unnamed(mut view: Value) -> Value {
    view.as_object_mut().unwrap().remove("identifier");
    view
}

fn opened(view: Value) -> Stage {
    let mut stage = Stage::waiting(view);
    stage.send(SceneEvent::Displayed);
    stage
}

#[test]
fn pagers_of_one_name_turn_together() {
    let mut stage = Stage::new(two_tours(2, 2));
    stage.tap("next A");
    assert_eq!(position(&stage, "A").page, 1);
    assert_eq!(position(&stage, "B").page, 1);
    assert!(!stage.is_enabled("next B"));
    stage.tap("back B");
    assert_eq!(position(&stage, "A").page, 0);
    let pager = pager(&stage, "B");
    let swipe = Swipe::Left;
    stage.send(SceneEvent::PagerSwiped { pager, swipe });
    assert_eq!(position(&stage, "A").page, 1);
}

#[test]
fn each_of_them_views_its_own_page_and_all_have_one_history() {
    let mut stage = opened(two_tours(2, 2));
    assert_eq!(
        views(&mut stage),
        ["A1 0/2 x1 after ", "B1 0/2 x1 after A1"]
    );
    stage.tap("next A");
    // Views that wait for the completion look back when they go out.
    assert_eq!(
        views(&mut stage),
        [
            "completed A2 1/2",
            "A2 1/2 x1 done after A1>B1>A2",
            "B2 1/2 x1 done after A1>B1>A2",
        ]
    );
    stage.tap("back B");
    assert_eq!(
        views(&mut stage),
        [
            "A1 0/2 x2 done after A1>B1>A2>B2>A1",
            "B1 0/2 x2 done after A1>B1>A2>B2>A1",
        ]
    );
    stage.send(SceneEvent::Gone);
    assert_eq!(views(&mut stage), ["summary A1>B1>A2>B2>A1>B1"]);
}

#[test]
fn only_the_last_of_them_runs_the_actions_of_its_page() {
    let mut stage = opened(two_tours(2, 2));
    stage.wait(1.0);
    assert_eq!(
        ran(&mut stage),
        ["show A1", "show B1", "start B1", "late B1"]
    );
    stage.tap("next A");
    stage.wait(1.0);
    assert_eq!(
        ran(&mut stage),
        ["show A2", "show B2", "start B2", "late B2"]
    );
}

#[test]
fn the_last_of_them_says_how_far_they_go() {
    let mut stage = opened(two_tours(2, 3));
    stage.tap("next A");
    views(&mut stage);
    stage.tap("next A");
    assert_eq!(position(&stage, "B").page, 2);
    assert_eq!(
        views(&mut stage),
        ["completed B3 2/3", "B3 2/3 x1 done after A1>B1>A2>B2"]
    );
    ran(&mut stage);
    // The first one shows nothing there. To it, its page is the one it had.
    stage.tap("back A");
    assert_eq!(ran(&mut stage), ["show A2", "show B2", "start B2"]);

    let mut stage = opened(two_tours(3, 2));
    views(&mut stage);
    stage.tap("next A");
    assert_eq!(
        views(&mut stage),
        [
            "completed A2 1/3",
            "A2 1/3 x1 done after A1>B1>A2",
            "B2 1/2 x1 done after A1>B1>A2",
        ]
    );
    assert!(!stage.is_enabled("next A"));
}

#[test]
fn a_page_without_a_place_in_the_shorter_pager_is_not_viewed_again() {
    let mut stage = opened(two_tours(2, 3));
    stage.tap("next A");
    stage.tap("next A");
    views(&mut stage);
    stage.tap("back A");
    assert_eq!(views(&mut stage), ["B2 1/3 x2 done after A1>B1>A2>B2>B3"]);
}

#[test]
fn a_pager_inside_another_of_its_name_goes_first() {
    let mut outer = pages("A", 3);
    let inner = tour("one", "B", pages("B", 3));
    outer[0]["view"] = column(vec![label("A1 text", json!({})), inner]);
    let mut stage = opened(tour("one", "A", outer));
    assert_eq!(
        views(&mut stage),
        ["B1 0/3 x1 after ", "A1 0/3 x1 after B1"]
    );
    stage.wait(1.0);
    assert_eq!(ran(&mut stage), ["late A1"]);
    stage.tap("next B");
    assert_eq!(position(&stage, "A").page, 1);
    assert_eq!(position(&stage, "B").page, 1);
}

#[test]
fn the_last_pager_of_the_layout_begins_its_page_when_it_comes_back() {
    let (a, b) = (pages("A", 2), pages("B", 2));
    let view = with_switch(tour("one", "A", a), tour("one", "B", b));
    let mut stage = opened(view);
    stage.wait(1.0);
    stage.take();
    // The page of the other one has begun, so its actions do not run now.
    stage.tap("off");
    stage.wait(1.0);
    assert_eq!(ran(&mut stage), Vec::<String>::new());
    stage.tap("next A");
    stage.wait(1.0);
    let reports = stage.take();
    stage.effects = reports.clone();
    assert_eq!(ran(&mut stage), ["show A2", "start A2", "late A2"]);
    stage.effects = reports;
    assert_eq!(
        views(&mut stage),
        ["completed A2 1/2", "A2 1/2 x1 done after A1>B1"]
    );
    stage.tap("on");
    let reports = stage.take();
    stage.effects = reports.clone();
    assert_eq!(ran(&mut stage), ["show B2", "start B2"]);
    stage.effects = reports;
    assert_eq!(views(&mut stage), ["B2 1/2 x1 done after A1>B1>A2"]);
}

#[test]
fn a_pager_that_comes_back_takes_its_place_in_the_layout_again() {
    // The first of them is off and on again. The path stays that of the last one.
    for (a, b) in [(2, 3), (3, 2), (3, 3)] {
        let first = tour("one", "A", pages("A", a));
        let last = tour("one", "B", pages("B", b));
        let mut stage = opened(switched(vec![switchable(first), last]));
        stage.tap("off");
        stage.tap("on");
        for letter in ["A", "B"] {
            let count = position(&stage, letter).path.len();
            assert_eq!(count, b, "{letter} with {a} and {b} pages");
        }
        // Its own page begins anew, and the next one is again that of the last.
        ran(&mut stage);
        stage.tap("next B");
        stage.wait(1.0);
        let next = ["show A2", "show B2", "start B2", "late B2"];
        assert_eq!(ran(&mut stage), next, "{a} and {b} pages");
    }
}

#[test]
fn a_pause_holds_all_of_them() {
    let pause = |id: &str, command: &str| button(id, json!({ "button_click": [command] }));
    let mut first = tour("one", "A", pages("A", 2));
    first["view"] = column(vec![
        first["view"].clone(),
        pause("pause", "pager_pause"),
        pause("resume", "pager_resume"),
    ]);
    let second = tour("one", "B", pages("B", 2));
    let mut stage = opened(column(vec![first, second]));
    stage.tap("pause");
    assert!(position(&stage, "B").is_paused);
    stage.take();
    stage.wait(1.0);
    assert_eq!(ran(&mut stage), Vec::<String>::new());
    stage.tap("resume");
    stage.wait(1.0);
    assert_eq!(ran(&mut stage), ["late B1"]);
}

#[test]
fn pagers_without_a_name_turn_together_and_report_no_pages() {
    let a = unnamed(tour("", "A", pages("A", 2)));
    let b = unnamed(tour("", "B", pages("B", 2)));
    let mut stage = opened(column(vec![a, b]));
    stage.tap("next A");
    assert_eq!(position(&stage, "B").page, 1);
    assert_eq!(ran(&mut stage)[..3], ["show A1", "show B1", "start B1"]);

    // On web the actions of the other pages never run without a name.
    let mut stage = opened(unnamed(tour("", "A", pages("A", 2))));
    stage.tap("next A");
    stage.wait(1.0);
    assert_eq!(ran(&mut stage), ["show A1", "start A1", "show A2"]);
    stage.tap("back A");
    assert_eq!(ran(&mut stage), ["show A1", "start A1"]);

    let mut stage = opened(unnamed(tour("", "A", pages("A", 2))));
    stage.tap("next A");
    stage.send(SceneEvent::Gone);
    assert_eq!(
        stage.take_report_types(),
        [
            "in_app_page_action",
            "in_app_display",
            "in_app_button_tap",
            "in_app_resolution",
        ]
    );
}

#[test]
fn a_report_names_the_page_that_came_last_on_screen() {
    let a = tour("one", "A", pages("A", 2));
    let b = tour("two", "B", pages("B", 2));
    let mut stage = opened(column(vec![a, b]));
    let page_of_last_tap = |stage: &mut Stage| {
        let mut effects = stage.take().into_iter();
        effects.find_map(|it| match it {
            SceneEffect::Report { report, context }
                if report.event_type() == "in_app_button_tap" =>
            {
                Some(context.pager?.page_identifier)
            }
            _ => None,
        })
    };
    stage.tap("next A");
    assert_eq!(page_of_last_tap(&mut stage), Some("B1".into()));
    stage.tap("next B");
    assert_eq!(page_of_last_tap(&mut stage), Some("A2".into()));
}

/// A tour with buttons that stop it and let it go on, and a label that shows
/// while its views hear of a pause.
fn told_tour(identifier: &str, letter: &str, pages: Vec<Value>) -> Value {
    let pause = |name: &str, command: &str| {
        button(
            &format!("{name} {letter}"),
            json!({ "button_click": [command] }),
        )
    };
    let mut tour = tour(identifier, letter, pages);
    tour["view"] = column(vec![
        tour["view"].clone(),
        pause("stop", "pager_pause"),
        pause("go", "pager_resume"),
        pause_label(letter),
    ]);
    tour
}

fn pause_label(name: &str) -> Value {
    let is_paused = json!({
        "scope": ["$pagers", "current"], "key": "paused", "value": { "equals": true },
    });
    let hint =
        json!({ "visibility": { "default": false, "invert_when_state_matches": is_paused } });
    label(&format!("{name} hears a pause"), hint)
}

/// Who hears of a pause, of the views outside and those in A and in B.
fn hearing(stage: &Stage) -> Vec<&'static str> {
    let hears = |it: &&str| stage.is_visible(&format!("{it} hears a pause"));
    ["outside", "A", "B"].into_iter().filter(hears).collect()
}

#[test]
fn every_view_hears_whether_the_first_pager_is_paused() {
    let all = ["outside", "A", "B"];
    for (a, b) in [
        (Some("one"), Some("two")),
        (None, Some("two")),
        (Some("one"), None),
    ] {
        let tour = |identifier: Option<&str>, letter: &str| {
            let tour = told_tour(identifier.unwrap_or_default(), letter, pages(letter, 2));
            if identifier.is_some() {
                tour
            } else {
                unnamed(tour)
            }
        };
        let (a, b) = (tour(a, "A"), tour(b, "B"));
        let mut stage = opened(column(vec![pause_label("outside"), a, b]));
        stage.tap("stop B");
        assert_eq!(hearing(&stage), Vec::<&str>::new());
        stage.tap("stop A");
        assert_eq!(hearing(&stage), all);
        stage.tap("go B");
        assert_eq!(hearing(&stage), all);
        stage.tap("go A");
        assert_eq!(hearing(&stage), Vec::<&str>::new());
    }

    // The outer one is the first.
    let mut outer = pages("A", 2);
    outer[0]["view"] = column(vec![
        label("A1 text", json!({})),
        told_tour("two", "B", pages("B", 2)),
    ]);
    let a = told_tour("one", "A", outer);
    let mut stage = opened(column(vec![pause_label("outside"), a]));
    stage.tap("stop B");
    assert_eq!(hearing(&stage), Vec::<&str>::new());
    stage.tap("stop A");
    assert_eq!(hearing(&stage), all);
}

#[test]
fn the_pager_that_was_on_screen_first_tells_of_its_pause_even_when_it_is_off() {
    let a = told_tour("one", "A", pages("A", 2));
    let b = told_tour("two", "B", pages("B", 2));
    let is_off =
        json!({ "default": true, "invert_when_state_matches": key_equals("off", json!(true)) });
    let mut stage = opened(with_state(column(vec![
        pause_label("outside"),
        with(a, json!({ "visibility": is_off })),
        b,
        setter("off", "off", json!(true)),
        setter("on", "off", json!(false)),
    ])));
    stage.tap("off");
    stage.tap("stop B");
    assert_eq!(hearing(&stage), Vec::<&str>::new());
    stage.tap("on");
    assert_eq!(hearing(&stage), Vec::<&str>::new());
    stage.tap("stop A");
    assert_eq!(hearing(&stage), ["outside", "A", "B"]);
    stage.tap("off");
    stage.tap("go B");
    assert_eq!(hearing(&stage), ["outside", "A", "B"]);
}

#[test]
fn a_pager_that_starts_off_tells_of_its_pause_after_the_others() {
    let is_on =
        json!({ "default": false, "invert_when_state_matches": key_equals("on", json!(true)) });
    let a = told_tour("one", "A", pages("A", 2));
    let mut stage = opened(with_state(column(vec![
        pause_label("outside"),
        with(a, json!({ "visibility": is_on })),
        told_tour("two", "B", pages("B", 2)),
        setter("on", "on", json!(true)),
    ])));
    stage.tap("on");
    stage.tap("stop A");
    assert_eq!(hearing(&stage), Vec::<&str>::new());
    stage.tap("stop B");
    assert_eq!(hearing(&stage), ["outside", "A", "B"]);
}

#[test]
fn a_pause_ends_when_one_of_them_comes_back() {
    for (name, is_going_on) in [("one", true), ("two", false)] {
        let a = told_tour("one", "A", pages("A", 2));
        let b = tour(name, "B", pages("B", 2));
        let mut stage = opened(with_switch(a, b));
        stage.tap("stop A");
        stage.tap("off");
        assert!(position(&stage, "A").is_paused);
        stage.tap("on");
        assert_eq!(position(&stage, "A").is_paused, !is_going_on);
        stage.take();
        stage.wait(1.0);
        assert_eq!(ran(&mut stage), ["late B1"]);
    }
}

fn commands(identifier: &str, letter: &str, count: usize, buttons: &[&[&str]]) -> Value {
    let mut tour = tour(identifier, letter, pages(letter, count));
    let button = |it: &&[&str]| button(&it.join("+"), json!({ "button_click": it }));
    let buttons = buttons.iter().map(button);
    tour["view"] = column([tour["view"].clone()].into_iter().chain(buttons).collect());
    tour
}

#[test]
fn a_pause_ends_with_a_turn_to_another_page() {
    let buttons: [&[&str]; 6] = [
        &["pager_pause"],
        &["pager_next"],
        &["pager_previous"],
        &["pager_next", "pager_pause"],
        &["pager_pause", "pager_next"],
        &["pager_next", "pager_previous"],
    ];
    let start = [
        (0, "pager_next", false),
        (0, "pager_next+pager_pause", false),
        (0, "pager_pause+pager_next", false),
        (0, "pager_next+pager_previous", true),
        (0, "pager_previous", true),
        (1, "pager_previous", false),
        (2, "pager_next", true),
    ];
    for (page, taps, is_paused) in start {
        let mut stage = opened(commands("one", "A", 3, &buttons));
        for _ in 0..page {
            stage.tap("pager_next");
        }
        stage.tap("pager_pause");
        stage.wait(4.0);
        assert!(position(&stage, "A").is_paused);
        stage.tap(taps);
        let after = position(&stage, "A").is_paused;
        assert_eq!(after, is_paused, "{taps} on page {page}");
    }
}

#[test]
fn a_pause_ends_when_the_page_around_the_pager_is_left() {
    let inner = || commands("inner", "B", 2, &[&["pager_pause"], &["pager_next"]]);
    let shown = |stage: &mut Stage| position(stage, "B").is_paused;
    for page in 0..2 {
        let mut outer = pages("A", 3);
        outer[0]["view"] = inner();
        let mut stage = opened(tour("outer", "A", outer));
        for _ in 0..page {
            stage.tap("pager_next");
        }
        stage.tap("pager_pause");
        stage.wait(4.0);
        assert!(shown(&mut stage));
        stage.tap("next A");
        stage.tap("back A");
        assert!(!shown(&mut stage), "on page {page}");
    }

    // A pager beside it that turns does not matter.
    let beside = tour("outer", "A", pages("A", 3));
    let mut stage = opened(column(vec![beside, inner()]));
    stage.tap("pager_pause");
    stage.tap("next A");
    stage.tap("back A");
    assert!(shown(&mut stage));
}

#[test]
fn pages_are_viewed_in_the_order_of_the_layout_whatever_their_pagers_share() {
    let parts = [("one", "A"), ("two", "B"), ("one", "C")];
    let tours = parts.map(|(name, letter)| tour(name, letter, pages(letter, 2)));
    let mut stage = opened(column(tours.to_vec()));
    let expected = ["A1 0/2 x1 after ", "B1 0/2 x1 after ", "C1 0/2 x1 after A1"];
    assert_eq!(views(&mut stage), expected);
}

#[test]
fn views_of_one_moment_name_each_other_when_the_turn_comes_to_the_end_or_leaves_it() {
    // Each step with the pages before a view, and how many of them came along with it.
    let forth_and_back = [
        ("next", 2, 0),
        ("next", 4, 1),
        ("back", 6, 1),
        ("back", 8, 0),
    ];
    let last_two = [
        ("next", 2, 1),
        ("back", 4, 1),
        ("next", 6, 1),
        ("back", 8, 1),
    ];
    for (count, steps) in [(3, forth_and_back), (2, last_two)] {
        let mut stage = opened(two_tours(count, count));
        for round in 0..2 {
            for (step, (direction, before, along)) in steps.into_iter().enumerate() {
                views(&mut stage);
                stage.tap(&format!("{direction} A"));
                let reports = stage.take_reports().into_iter();
                let views = reports.filter(|it| it[0] == "in_app_page_view");
                let counts: Vec<_> = views
                    .map(|it| it[1]["page_history"].as_array().unwrap().len())
                    .collect();
                let before = before + 8 * round;
                let expected = if along == 1 {
                    [before + 1, before + 1]
                } else {
                    [before, before + 1]
                };
                assert_eq!(
                    counts, expected,
                    "{count} pages, round {round}, step {step}"
                );
            }
        }
    }
}

#[test]
fn views_of_one_moment_count_each_other_when_the_turn_comes_to_the_end_or_leaves_it() {
    let tours = |count| {
        let [a, b] = ["A", "B"].map(|it| tour("one", it, pages("P", count)));
        column(vec![a, b])
    };
    for (count, turns) in [
        (
            3,
            "next 1 2, next 2 2, back 4 4, back 3 4, next 5 6, next 4 4",
        ),
        (2, "next 2 2, back 4 4, next 4 4, back 6 6"),
    ] {
        let mut stage = opened(tours(count));
        for turn in turns.split(", ") {
            views(&mut stage);
            let (direction, expected) = turn.split_once(' ').unwrap();
            stage.tap(&format!("{direction} A"));
            let reports = stage.take_reports().into_iter();
            let views = reports.filter(|it| it[0] == "in_app_page_view");
            let times: Vec<_> = views.map(|it| it[1]["viewed_count"].to_string()).collect();
            assert_eq!(times.join(" "), expected, "{count} pages, {turn}");
        }
    }
}
