//! Pages, and all the ways to turn them.

use std::time::Duration;

use airship_layout::environment::LayoutDirection;
use airship_layout::model::AirshipLayout;
use airship_scene_view::SceneViewEvent;
use gpui::{TestAppContext, point, px, rgb};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{BROWSER_RING, Host, Scene, full, layout};

pub fn three() -> Vec<Value> {
    ["one", "two", "three"]
        .map(|name| page(name, json!({})))
        .into()
}

pub fn turner(identifier: &str, behavior: &str) -> Value {
    button(
        identifier,
        json!({ "button_click": [behavior], "enabled": [behavior] }),
    )
}

/// `view` in the size in which the pages of the Web SDK were measured.
pub fn measured(view: Value) -> AirshipLayout {
    let placement = json!({ "size": { "width": 432, "height": 448 } });
    layout(&modal(placement, json!({}), view))
}

/// How far the label is from the left side of the pager. The window of the tests
/// draws two dots for each px, so places are cut to the half px.
pub fn left_of(scene: &mut Scene<'_>, text: &'static str) -> f32 {
    f32::from(scene.at(text).left() - scene.at("pages").left())
}

/// The same 100, 250, 400 and 500 ms from now.
fn slide_of(scene: &mut Scene<'_>, text: &'static str) -> [f32; 4] {
    [0.1, 0.15, 0.15, 0.1].map(|seconds| {
        scene.wait(seconds);
        left_of(scene, text)
    })
}

/// The page that stands in the pager, once nothing moves.
pub fn shown(scene: &mut Scene<'_>) -> Vec<&'static str> {
    scene.wait(0.6);
    let pages = scene.at("pages");
    ["one text", "two text", "three text"]
        .into_iter()
        .filter(|name| scene.has(name) && scene.at(name).left() == pages.left())
        .collect()
}

/// Three gestures of a pager that do nothing but report.
pub fn every_gesture() -> Value {
    json!([
        { "type": "hold", "identifier": "hold", "press_behavior": {}, "release_behavior": {} },
        { "type": "swipe", "identifier": "up", "direction": "up", "behavior": {} },
        { "type": "tap", "identifier": "tap", "location": "any", "behavior": {} },
    ])
}

/// The buttons and gestures that were reported, "page" for a drag that turned the page.
pub fn reported(scene: &mut Scene<'_>) -> Vec<String> {
    let reports = scene.reports().into_iter();
    let names = reports.filter_map(|report| {
        let name = match report[0].as_str()? {
            "in_app_page_swipe" => return Some("page".to_owned()),
            "in_app_gesture" => &report[1]["gesture_identifier"],
            "in_app_button_tap" => &report[1]["button_identifier"],
            _ => return None,
        };
        name.as_str().map(Into::into)
    });
    names.collect()
}

fn page_swipes(scene: &mut Scene<'_>) -> usize {
    let reports = scene.reports();
    reports
        .iter()
        .filter(|it| it[0] == "in_app_page_swipe")
        .count()
}

#[gpui::test]
fn buttons_turn_the_pages(cx: &mut TestAppContext) {
    let buttons = vec![
        turner("next", "pager_next"),
        turner("back", "pager_previous"),
    ];
    let mut scene = Scene::open(cx, full(tour(json!({}), three(), buttons)));
    scene.click("back");
    assert_eq!(shown(&mut scene), ["one text"]);
    scene.click("next");
    assert_eq!(shown(&mut scene), ["two text"]);
    scene.click("next");
    scene.click("next");
    assert_eq!(shown(&mut scene), ["three text"]);
    scene.click("back");
    assert_eq!(shown(&mut scene), ["two text"]);
}

#[gpui::test]
fn every_change_of_page_slides_for_half_a_second(cx: &mut TestAppContext) {
    let next = turner("next", "pager_next");
    let mut scene = Scene::settled(cx, measured(tour(json!({}), three(), vec![next])));
    let start = scene.at("pages").center();
    scene.click("next");
    assert_eq!(left_of(&mut scene, "two text"), 432.);
    assert_eq!(slide_of(&mut scene, "two text"), [272.5, 99., 19., 0.]);
    scene.drag(start, point(px(-200.), px(0.)));
    assert_eq!(slide_of(&mut scene, "three text"), [146.5, 53., 10.5, 0.]);
    scene.drag(start, point(px(40.), px(0.)));
    assert_eq!(slide_of(&mut scene, "three text"), [25., 9., 2., 0.]);
}

#[gpui::test]
fn a_jump_passes_the_pages_between(cx: &mut TestAppContext) {
    let next = button("next", json!({ "button_click": ["pager_next_or_first"] }));
    let mut scene = Scene::settled(cx, measured(tour(json!({}), three(), vec![next])));
    scene.click("next");
    scene.wait(0.1);
    scene.click("next");
    scene.wait(0.1);
    assert_eq!(shown(&mut scene), ["three text"]);
    scene.click("next");
    scene.wait(0.1);
    assert_eq!(left_of(&mut scene, "two text"), -113.);
    assert_eq!(left_of(&mut scene, "three text"), 319.);
    scene.wait(0.15);
    assert_eq!(left_of(&mut scene, "one text"), -197.5);
    assert_eq!(left_of(&mut scene, "two text"), 234.5);
    assert_eq!(shown(&mut scene), ["one text"]);
}

#[gpui::test]
fn without_motion_a_page_is_there_at_once(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let next = turner("next", "pager_next");
    let mut scene = Scene::settled(cx, measured(tour(json!({}), three(), vec![next])));
    let start = scene.at("pages").center();
    scene.click("next");
    assert_eq!(left_of(&mut scene, "two text"), 0.);
    assert!(!scene.has("one text"));
    let end = scene.pull(start, &[(-40., 0., 10)]);
    assert_eq!(left_of(&mut scene, "two text"), -40.);
    scene.pull_on(start, &[(-40., 0., 1000), (-40., 0., 1000)]);
    scene.release(end);
    assert_eq!(left_of(&mut scene, "two text"), 0.);
}

#[gpui::test]
fn a_drag_turns_the_page_if_it_is_far_or_fast_enough(cx: &mut TestAppContext) {
    // A quarter of the pager is 108 px.
    let slow = |x: f32| vec![(-10., 0., 10), (x, 0., 1290), (x, 0., 1300)];
    for (way, page) in [
        (slow(-100.), "one text"),
        (slow(-110.), "two text"),
        (vec![(-10., 0., 10), (-40., 0., 30)], "two text"),
        (vec![(-7., 0., 10)], "one text"),
        (vec![(-10., -12., 10), (-200., -12., 30)], "one text"),
    ] {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, measured(tour(json!({}), three(), vec![])));
        let start = scene.at("pages").center();
        scene.reports();
        let end = scene.pull(start, &way);
        scene.release(end);
        assert_eq!(shown(&mut scene), [page], "{way:?}");
        let turns = usize::from(page == "two text");
        assert_eq!(page_swipes(&mut scene), turns, "{way:?}");
    }
}

#[gpui::test]
fn pages_follow_the_pointer_from_eight_px_on(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, measured(tour(json!({}), three(), vec![])));
    let start = scene.at("pages").center();
    scene.pull(start, &[(-7., 0., 10)]);
    assert_eq!(left_of(&mut scene, "one text"), 0.);
    assert!(!scene.has("two text"));
    scene.pull_on(start, &[(-8., 0., 10)]);
    assert_eq!(left_of(&mut scene, "one text"), -8.);
    assert_eq!(left_of(&mut scene, "two text"), 424.);
    scene.pull_on(start, &[(-150., 90., 10)]);
    assert_eq!(left_of(&mut scene, "one text"), -150.);
    scene.release(start);
    assert_eq!(shown(&mut scene), ["one text"]);

    scene.pull(start, &[(-8., -8., 10), (-150., -8., 10)]);
    assert_eq!(left_of(&mut scene, "one text"), 0., "it goes up as much");
}

#[gpui::test]
fn the_first_and_the_last_page_give_way_a_little(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, measured(tour(json!({}), three(), vec![])));
    let start = scene.at("pages").center();
    scene.reports();
    let end = scene.pull(start, &[(10., 0., 10), (100., 0., 10)]);
    assert_eq!(left_of(&mut scene, "one text"), 35.);
    scene.release(end);
    assert_eq!(slide_of(&mut scene, "one text"), [22., 8., 1.5, 0.]);
    assert_eq!(page_swipes(&mut scene), 0);

    for page in ["two text", "three text"] {
        scene.drag(start, point(px(-200.), px(10.)));
        assert_eq!(shown(&mut scene), [page]);
    }
    scene.pull(start, &[(-10., 0., 10), (-100., 0., 10)]);
    assert_eq!(left_of(&mut scene, "three text"), -35.);
}

#[gpui::test]
fn a_drag_takes_pages_over_where_they_are(cx: &mut TestAppContext) {
    let next = turner("next", "pager_next");
    let mut scene = Scene::settled(cx, measured(tour(json!({}), three(), vec![next])));
    let start = scene.at("pages").center();
    scene.click("next");
    scene.pull(start, &[]);
    scene.wait(0.1);
    assert_eq!(
        left_of(&mut scene, "two text"),
        272.5,
        "a press stops nothing"
    );
    let end = scene.pull_on(start, &[(-10., 0., 0)]);
    assert_eq!(left_of(&mut scene, "two text"), 262.5);
    scene.wait(1.);
    assert_eq!(left_of(&mut scene, "two text"), 262.5);
    scene.release(end);
    assert_eq!(shown(&mut scene), ["one text"], "page two is too far away");
}

#[gpui::test]
fn a_drag_goes_on_outside_of_the_pager(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, measured(tour(json!({}), three(), vec![])));
    let start = scene.at("pages").origin + point(px(20.), px(200.));
    let end = scene.pull(start, &[(-10., 0., 10), (-150., 0., 30)]);
    assert_eq!(left_of(&mut scene, "one text"), -150.);
    scene.release(end);
    assert_eq!(shown(&mut scene), ["two text"]);
}

#[gpui::test]
fn a_page_that_comes_by_itself_ends_a_drag(cx: &mut TestAppContext) {
    let mut pages = three();
    pages[0] = page("one", lasts(1.));
    let layout = measured(tour(json!({}), pages, vec![]));
    let mut other = cx.clone();
    let mut scene = Scene::settled(&mut other, layout.clone());
    let start = scene.at("pages").center();
    scene.pull(start, &[(-10., 0., 10), (-50., 0., 90)]);
    scene.wait(0.4);
    assert_eq!(left_of(&mut scene, "two text"), 382.);
    scene.pull_on(start, &[(-200., 0., 0)]);
    assert_eq!(slide_of(&mut scene, "two text"), [241., 87.5, 17., 0.]);
    scene.release(start + point(px(-300.), px(0.)));
    assert_eq!(shown(&mut scene), ["two text"]);
    assert_eq!(page_swipes(&mut scene), 0);

    // A press that waits goes on with the new page.
    let mut scene = Scene::settled(cx, layout);
    scene.pull(start, &[]);
    scene.wait(0.6);
    assert_eq!(shown(&mut scene), ["two text"]);
    let end = scene.pull_on(start, &[(-10., 0., 10), (-150., 0., 30)]);
    assert_eq!(left_of(&mut scene, "two text"), -150.);
    scene.release(end);
    assert_eq!(shown(&mut scene), ["three text"]);
}

#[gpui::test]
fn a_page_with_nowhere_to_go_follows_no_drag(cx: &mut TestAppContext) {
    let alone = tour(json!({}), vec![page("one", json!({}))], vec![]);
    let next = json!([{
        "page_id": "two",
        "when_state_matches": { "key": "ready", "value": { "equals": true } },
    }]);
    let leads = |to: Value| json!({ "branching": { "next_page": { "selectors": to } } });
    let pages = vec![page("one", leads(next)), page("two", leads(json!([])))];
    let choose = setter("choose", "ready", json!(true));
    let mut undecided = tour(json!({}), pages, vec![choose]);
    undecided["branching"] = json!({ "pager_completions": [] });
    for view in [alone, with_state(undecided.clone())] {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, measured(view));
        let start = scene.at("pages").center();
        scene.pull(start, &[(-10., 0., 10), (-100., 0., 10)]);
        assert_eq!(left_of(&mut scene, "one text"), 0.);
    }
    let mut scene = Scene::settled(cx, measured(with_state(undecided)));
    let start = scene.at("pages").center();
    scene.click("choose");
    scene.pull(start, &[(-10., 0., 10), (-100., 0., 10)]);
    assert_eq!(left_of(&mut scene, "one text"), -100.);
    assert_eq!(left_of(&mut scene, "two text"), 332.);
}

#[gpui::test]
fn right_to_left_mirrors_the_pages(cx: &mut TestAppContext) {
    let layout = measured(tour(json!({}), three(), vec![]));
    let mut scene = Scene::with(cx, layout, Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    let start = scene.at("pages").center();
    let end = scene.pull(start, &[(10., 0., 10), (200., 0., 1000)]);
    assert_eq!(left_of(&mut scene, "two text"), -232.);
    scene.release(end);
    assert_eq!(slide_of(&mut scene, "two text"), [-146.5, -53., -10.5, 0.]);
    scene.drag(start, point(px(-200.), px(0.)));
    assert_eq!(shown(&mut scene), ["one text"]);
    scene.pull(start, &[(-10., 0., 10), (-100., 0., 10)]);
    assert_eq!(left_of(&mut scene, "one text"), -35.);
}

#[gpui::test]
fn keys_and_the_wheel_turn_no_page(cx: &mut TestAppContext) {
    let mut other = cx.clone();
    let mut scene = Scene::open(&mut other, full(tour(json!({}), three(), vec![])));
    // On the page, its controller and the pager.
    scene.press("right tab right tab right");
    assert_eq!(shown(&mut scene), ["one text"]);
    let middle = scene.at("pages").center();
    for _ in 0..5 {
        scene.wheel(middle, point(px(-30.), px(2.)));
    }
    assert_eq!(shown(&mut scene), ["one text"]);

    // Nor do they stand in for the gestures of a story.
    let mut scene = Scene::open(cx, full(story()));
    scene.press("right down tab tab right down");
    scene.cx.simulate_keystrokes("space");
    assert_eq!(shown(&mut scene), ["one text"]);
    scene.wait(1.7);
    assert_eq!(shown(&mut scene), ["two text"]);
}

#[gpui::test]
fn a_button_that_ends_with_the_pages_keeps_its_place(cx: &mut TestAppContext) {
    let buttons = vec![turner("next", "pager_next"), button("more", json!({}))];
    let mut scene = Scene::open(cx, full(tour(json!({}), three(), buttons)));
    scene.press("tab enter");
    scene.wait(0.1);
    scene.press("tab enter");
    assert_eq!(shown(&mut scene), ["three text"]);
    scene.press("tab");
    assert_eq!(scene.focused(), "next label");
    scene.press("tab");
    assert_eq!(scene.focused(), "more label");
}

#[gpui::test]
fn a_pager_can_forbid_swipes(cx: &mut TestAppContext) {
    let never = json!({ "disable_swipe": true });
    let not_now = json!({ "disable_swipe_when": [{
        "when_state_matches": { "key": "locked", "value": { "equals": true } },
        "directions": { "type": "horizontal" },
    }] });
    for pager in [never, not_now] {
        let mut cx = cx.clone();
        let lock = setter("lock", "locked", json!(true));
        let view = with_state(tour(pager, three(), vec![lock]));
        let mut scene = Scene::settled(&mut cx, measured(view));
        let start = scene.at("pages").center();
        scene.click("lock");
        let end = scene.pull(start, &[(-10., 0., 10), (-200., 0., 30)]);
        assert_eq!(left_of(&mut scene, "one text"), 0.);
        scene.release(end);
        assert_eq!(shown(&mut scene), ["one text"]);
    }
}

/// Three pages of two seconds, with the gestures of a story.
fn story() -> Value {
    let pages = ["one", "two", "three"].map(|name| page(name, lasts(2.)));
    let tap = |location: &str, behavior: &str| {
        json!({
            "type": "tap", "identifier": location, "location": location,
            "behavior": { "behaviors": [behavior] },
        })
    };
    let hold = json!({
        "type": "hold", "identifier": "hold",
        "press_behavior": { "behaviors": ["pager_pause"] },
        "release_behavior": { "behaviors": ["pager_resume"] },
    });
    let gestures = json!([
        tap("start", "pager_previous"), tap("end", "pager_next"), hold,
        {
            "type": "swipe", "identifier": "close", "direction": "down",
            "behavior": { "behaviors": ["dismiss"] },
        },
    ]);
    let indicator = json!({
        "type": "story_indicator", "source": { "type": "pager" },
        "style": {
            "type": "linear_progress", "direction": "horizontal", "sizing": "equal", "spacing": 4,
            "progress_color": hex("#000000"), "track_color": hex("#AAAAAA"),
        },
    });
    let pager = json!({ "disable_swipe": true, "gestures": gestures });
    tour(pager, pages.into(), vec![indicator])
}

#[gpui::test]
fn a_story_plays_its_pages_and_ends(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(story()));
    assert_eq!(shown(&mut scene), ["one text"]);
    scene.wait(1.7);
    assert_eq!(shown(&mut scene), ["two text"]);
    scene.wait(1.7);
    assert_eq!(shown(&mut scene), ["three text"]);
    assert!(!scene.is_dismissed());
    scene.wait(2.5);
    assert!(scene.is_dismissed());
}

#[gpui::test]
fn a_story_goes_by_taps_at_its_sides(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(story()));
    let area = scene.at("pages");
    let (left, right) = (px(20.), area.size.width - px(20.));
    scene.click_at(point(right, area.center().y));
    assert_eq!(shown(&mut scene), ["two text"]);
    scene.click_at(point(left, area.center().y));
    assert_eq!(shown(&mut scene), ["one text"]);
}

#[gpui::test]
fn a_tap_is_short_and_ends_where_it_began(cx: &mut TestAppContext) {
    // From the press to the release, and the page after it.
    for (ms, way, page) in [
        (360, 30., "two text"),
        (360, 31., "one text"),
        (500, 0., "one text"),
    ] {
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, full(story()));
        let area = scene.at("pages");
        let right = point(area.right() - px(60.), area.center().y);
        let end = scene.pull(right, &[(way, 0., ms)]);
        scene.release(end);
        assert_eq!(shown(&mut scene), [page], "{way} px in {ms} ms");
    }
}

#[gpui::test]
fn a_story_stands_still_while_it_is_held(cx: &mut TestAppContext) {
    // For how long it is pressed, and what is left of the 2 s of the page then.
    // A press only holds it from 0.4 s on.
    for (pressed, left) in [(0.3, 1.7), (5., 1.6)] {
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, full(story()));
        let middle = scene.at("pages").center();
        scene.pull(middle, &[]);
        scene.wait(pressed);
        scene.release(middle);
        scene.wait(left - 0.7);
        assert_eq!(shown(&mut scene), ["one text"], "{pressed} s");
        scene.wait(0.1);
        assert_eq!(shown(&mut scene), ["two text"], "{pressed} s");
    }
}

/// The Web SDK would hold it for good.
#[gpui::test]
fn a_held_story_goes_on_when_it_is_let_go_of_elsewhere(cx: &mut TestAppContext) {
    let view = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(300), story()),
            sized(json!("100%"), json!(30), button("more", json!({}))),
        ],
    );
    let mut scene = Scene::open(cx, full(view));
    let start = scene.at("pages").center();
    scene.pull(start, &[]);
    scene.wait(5.);
    assert_eq!(shown(&mut scene), ["one text"]);
    let elsewhere = scene.at("more").center();
    scene.release(elsewhere);
    scene.wait(2.);
    assert_eq!(shown(&mut scene), ["two text"]);
}

/// The page with a picture that is still on its way.
fn waits_for_a_picture() -> Vec<Value> {
    let picture = json!({
        "type": "media", "media_type": "image", "media_fit": "center_inside",
        "url": "https://example.com/a.png",
    });
    let view = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(30), label("one text")),
            sized(json!(50), json!(50), picture),
        ],
    );
    vec![
        merged(json!({ "identifier": "one", "view": view }), lasts(2.)),
        page("two", json!({})),
    ]
}

#[gpui::test]
fn a_page_waits_for_its_picture_but_not_forever(cx: &mut TestAppContext) {
    let host = Host {
        has_no_images: true,
        ..Host::default()
    };
    let layout = full(tour(json!({}), waits_for_a_picture(), vec![]));
    let mut scene = Scene::with(cx, layout, host, |_| {});
    scene.wait(29.);
    assert_eq!(shown(&mut scene), ["one text"]);
    scene.wait(3.);
    assert_eq!(shown(&mut scene), ["two text"]);
}

#[gpui::test]
fn a_page_waits_for_its_picture_while_another_shows(cx: &mut TestAppContext) {
    let host = Host {
        slow_images: Some(cx.background_executor.clone()),
        ..Host::default()
    };
    let layout = measured(tour(json!({}), waits_for_a_picture(), vec![]));
    let mut scene = Scene::with(cx, layout, host, |_| {});
    let middle = scene.at("pages").center();
    let turn = |scene: &mut Scene<'_>, by: f32| scene.drag(middle, point(px(by), px(0.)));
    turn(&mut scene, -200.);
    turn(&mut scene, 200.);
    scene.wait(2.2);
    assert_eq!(shown(&mut scene), ["one text"], "still on its way");

    turn(&mut scene, -200.);
    scene.wait(1.);
    turn(&mut scene, 200.);
    assert_eq!(shown(&mut scene), ["one text"]);
    scene.wait(1.8);
    assert_eq!(shown(&mut scene), ["two text"], "it came meanwhile");
}

#[gpui::test]
fn a_story_closes_by_a_swipe_down(cx: &mut TestAppContext) {
    for (way, closes) in [(240., false), (260., true)] {
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, full(story()));
        let middle = scene.at("pages").center();
        scene.drag(middle, point(px(0.), px(way)));
        scene.wait(0.5);
        assert_eq!(scene.is_dismissed(), closes, "{way} px");
    }
}

/// What a press comes to can be more than one thing, in the order of the Web SDK.
#[gpui::test]
fn a_press_can_turn_the_page_and_hold_it_and_swipe(cx: &mut TestAppContext) {
    type Way = (&'static [(f32, f32, u64)], &'static [&'static str]);
    let ways: [Way; 7] = [
        (&[(5., 0., 100)], &["tap"]),
        (&[(-5., 0., 500)], &["hold"]),
        (&[(0., -300., 500)], &["hold", "up"]),
        // A drag of the pages takes the place of what has not begun yet.
        (&[(-10., 0., 100)], &[]),
        (&[(-10., 0., 300), (-10., 0., 900)], &[]),
        (&[(-10., 0., 100), (-112., -430., 100)], &["page", "up"]),
        (
            &[(-10., 0., 500), (-112., -430., 100)],
            &["page", "hold", "up"],
        ),
    ];
    for (way, expected) in ways {
        let mut cx = cx.clone();
        let view = tour(json!({ "gestures": every_gesture() }), three(), vec![]);
        let mut scene = Scene::settled(&mut cx, measured(view));
        scene.take_events();
        let start = scene.at("pages").bottom_right() - point(px(56.), px(4.));
        let end = scene.pull(start, way);
        scene.release(end);
        assert_eq!(reported(&mut scene), expected, "{way:?}");
    }
}

#[gpui::test]
fn a_story_stands_still_while_nobody_can_see_it(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(story()));
    let view = scene.view.clone();
    view.update_in(scene.cx, |view, window, cx| {
        view.set_on_page(false, window, cx)
    });
    scene.wait(10.);
    assert_eq!(shown(&mut scene), ["one text"]);
    view.update_in(scene.cx, |view, window, cx| {
        view.set_on_page(true, window, cx)
    });
    scene.wait(2.);
    assert_eq!(shown(&mut scene), ["two text"]);
}

#[gpui::test]
fn a_pager_says_which_page_it_is(cx: &mut TestAppContext) {
    let dots = json!({
        "type": "pager_indicator", "spacing": 4, "bindings": bindings(),
    });
    let below = vec![dots, turner("next", "pager_next")];
    let mut scene = Scene::open(cx, full(tour(json!({}), three(), below)));
    assert!(scene.names_of("Group").contains(&"1 / 3".to_owned()));
    scene.click("next");
    let names = scene.names_of("Group");
    assert!(names.contains(&"2 / 3".to_owned()), "{names:?}");
}

/// A modal of 300 by 200 points with three pages over an indicator.
fn over(pages: Vec<Value>, size: [Value; 2], indicator: Value) -> AirshipLayout {
    let [width, height] = size;
    let items = vec![
        sized(
            json!("100%"),
            json!("100%"),
            json!({ "type": "pager", "items": pages }),
        ),
        sized(width, height, indicator),
    ];
    let view = json!({
        "type": "pager_controller", "identifier": "tour", "view": list("vertical", items),
    });
    let placement = json!({ "size": { "width": 300, "height": 200 } });
    layout(&modal(placement, json!({}), view))
}

/// Dots that are red for the page that shows and blue for the others.
fn dots(extra: Value) -> Value {
    let look = |color: &str| json!({ "shapes": [{ "type": "ellipse", "aspect_ratio": 1, "color": hex(color) }] });
    let dots = json!({
        "type": "pager_indicator",
        "bindings": { "selected": look("#FF0000"), "unselected": look("#0000FF") },
    });
    merged(dots, extra)
}

#[gpui::test]
fn dots_are_as_high_as_their_view_up_to_32_points(cx: &mut TestAppContext) {
    for (height, side, top) in [
        (json!(20), 20., 180.),
        (json!(60), 32., 140.),
        (json!("auto"), 32., 168.),
    ] {
        let size = [json!("100%"), height];
        let mut scene = Scene::settled(cx, over(three(), size, dots(json!({}))));
        let left = 150. - side * 1.5;
        assert_eq!(scene.boxes("panel", 0xFF0000), [[left, top, side, side]]);
        assert_eq!(
            scene.boxes("panel", 0x0000FF),
            [1., 2.].map(|dot| [left + side * dot, top, side, side])
        );
    }
}

#[gpui::test]
fn spacing_is_between_the_dots_and_at_both_ends(cx: &mut TestAppContext) {
    let size = [json!("auto"), json!(20)];
    let dots = dots(json!({ "spacing": 6, "background_color": hex("#00FF00") }));
    let mut scene = Scene::settled(cx, over(three(), size, dots));
    assert_eq!(scene.boxes("panel", 0x00FF00), [[108., 180., 84., 20.]]);
    assert_eq!(scene.boxes("panel", 0xFF0000), [[114., 180., 20., 20.]]);
    assert_eq!(
        scene.boxes("panel", 0x0000FF),
        [[140., 180., 20., 20.], [166., 180., 20., 20.]]
    );
}

#[gpui::test]
fn the_look_of_an_indicator_is_around_its_dots(cx: &mut TestAppContext) {
    let look = json!({
        "spacing": 4,
        "background_color": hex("#00FF00"),
        "border": { "stroke_width": 2, "stroke_color": hex("#112233"), "radius": 6 },
    });
    for (width, height, bounds, dot) in [
        (
            json!(200),
            json!(40),
            [92., 160., 116., 40.],
            [98., 162., 32.],
        ),
        (
            json!("100%"),
            json!("auto"),
            [92., 164., 116., 36.],
            [98., 166., 32.],
        ),
        (
            json!(200),
            json!(24),
            [110., 176., 80., 24.],
            [116., 178., 20.],
        ),
    ] {
        let mut scene = Scene::settled(cx, over(three(), [width, height], dots(look.clone())));
        assert_eq!(scene.boxes("panel", 0x00FF00), [bounds]);
        let [left, top, side] = dot;
        assert_eq!(scene.boxes("panel", 0xFF0000), [[left, top, side, side]]);
    }
    // Dots without enough room give way, but the space between them does not.
    for (spacing, bounds) in [(4, [120., 160., 60., 40.]), (40, [68., 160., 164., 40.])] {
        let look = merged(look.clone(), json!({ "spacing": spacing }));
        let narrow = over(three(), [json!(60), json!(40)], dots(look));
        let mut scene = Scene::settled(cx, narrow);
        assert_eq!(scene.boxes("panel", 0x00FF00), [bounds]);
    }
}

/// As with any other box.
#[gpui::test]
fn the_fill_of_an_indicator_ends_at_its_border_and_its_shadow_is_around_it(
    cx: &mut TestAppContext,
) {
    let faint = |color: &str| json!({ "default": { "hex": color, "alpha": 0.5 } });
    let look = json!({
        "spacing": 4,
        "background_color": faint("#0000FF"),
        "border": { "stroke_width": 8, "stroke_color": faint("#FF0000"), "radius": 10 },
        "shadow": { "selectors": [{ "shadow": { "box_shadow": {
            "color": hex("#000000"), "radius": 4, "blur_radius": 0, "offset_x": 0, "offset_y": 0,
        } } }] },
    });
    let mut scene = Scene::settled(cx, over(three(), [json!(200), json!(40)], dots(look)));
    let corner = scene.at("dots").origin;
    let at = |x: f32, y: f32| corner + point(px(x), px(y));
    assert_eq!(scene.color_at(at(4., 20.)), 0xFF8080, "the border");
    assert_eq!(scene.color_at(at(9.5, 20.)), 0x8080FF, "the fill");
    let shadows = [(-2., 20.), (4., 20.), (9.5, 20.)].map(|(x, y)| scene.shadows_at(at(x, y)));
    assert_eq!(shadows, [1, 0, 0]);
}

#[gpui::test]
fn a_click_on_a_dot_puts_the_focus_and_its_ring_there(cx: &mut TestAppContext) {
    let below = vec![
        dots(json!({ "spacing": 6 })),
        button("send", json!({})),
        button("last", json!({})),
    ];
    let mut scene = Scene::open(cx, full(tour(json!({}), three(), below)));
    for dot in ["dot 1", "dot 0", "dot 1"] {
        scene.click(dot);
        assert_eq!(scene.lines_around(dot), BROWSER_RING, "{dot}");
        assert_eq!(shown(&mut scene), ["one text"]);
    }
    assert_eq!(scene.lines_around("dot 0"), []);
    scene.press("enter");
    assert_eq!(scene.lines_around("dot 1"), BROWSER_RING);
    scene.press("tab");
    assert_eq!(scene.stop(), "send label");
    assert_eq!(scene.lines_around("dot 1"), []);
    // The tab key passes the dots by, and the space between them has no ring.
    assert!(!scene.round().contains(&String::new()));
    let gap = scene.at("dot 1").origin - point(px(3.), px(-3.));
    scene.click_at(gap);
    assert_eq!(scene.lines_around("dots"), []);
    scene.press("tab");
    assert_eq!(scene.stop(), "send label");
}

/// Bars that are red as far as the page has come and blue where it has not.
fn bars(style: Value) -> Value {
    let base = json!({
        "type": "linear_progress", "direction": "horizontal", "sizing": "equal",
        "progress_color": hex("#FF0000"), "track_color": hex("#0000FF"),
    });
    json!({
        "type": "story_indicator", "source": { "type": "pager" }, "style": merged(base, style),
    })
}

#[gpui::test]
fn a_story_has_an_equal_bar_for_each_page(cx: &mut TestAppContext) {
    for style in [
        json!({}),
        json!({ "direction": "vertical" }),
        json!({ "sizing": "page_duration" }),
        json!({ "inactive_segment_scaler": 0 }),
    ] {
        let pages = [2., 4., 8.].map(|seconds| page("page", lasts(seconds)));
        let size = [json!("100%"), json!(20)];
        let mut scene = Scene::settled(cx, over(pages.into(), size, bars(style.clone())));
        assert_eq!(
            scene.boxes("panel", 0x0000FF),
            [
                [0., 180., 100., 20.],
                [100., 185., 100., 10.],
                [200., 185., 100., 10.],
            ],
            "{style}"
        );
    }
}

#[gpui::test]
fn a_page_without_a_clock_fills_its_bar_to_the_corners(cx: &mut TestAppContext) {
    let size = [json!("100%"), json!("auto")];
    let mut scene = Scene::settled(cx, over(three(), size, bars(json!({ "spacing": 6 }))));
    assert_eq!(scene.boxes("panel", 0xFF0000), [[0., 194., 96., 6.]]);
    let corner = scene.at("panel").origin + point(px(0.5), px(194.5));
    assert_eq!(scene.fill_at(corner), Some(rgb(0xFF0000).into()));
}

#[gpui::test]
fn reports_say_on_which_page_they_happened(cx: &mut TestAppContext) {
    let buttons = vec![turner("next", "pager_next"), button("ok", json!({}))];
    let mut scene = Scene::open(cx, full(tour(json!({}), three(), buttons)));
    scene.click("next");
    scene.take_events();
    scene.click("ok");
    let events = scene.take_events();
    let [SceneViewEvent::Report { context, .. }] = events.as_slice() else {
        panic!("{events:?}");
    };
    let pager = context.pager.as_ref().unwrap();
    assert_eq!(
        (pager.page_identifier.as_str(), pager.page_index),
        ("two", 1)
    );
}

#[gpui::test]
fn a_link_is_no_tap_on_the_pager(cx: &mut TestAppContext) {
    const LINK: &str = "[terms](https://example.com/terms)";
    let mut pages = three();
    pages[0] = json!({ "identifier": "one", "view": column(vec![label(LINK), label("aside")]) });
    let tap = json!({
        "type": "tap", "identifier": "on", "location": "any",
        "behavior": { "behaviors": ["pager_next"] },
    });
    let pager = json!({ "disable_swipe": true, "gestures": [tap] });
    let mut scene = Scene::open(cx, full(tour(pager, pages, vec![])));
    let link = scene.at(LINK);
    scene.click_at(link.origin + point(px(10.), px(8.)));
    assert_eq!(scene.urls(), ["https://example.com/terms"]);
    scene.wait(0.4);
    assert!(scene.has(LINK));
    scene.click("aside");
    assert_eq!(shown(&mut scene), ["two text"]);
}

#[gpui::test]
fn a_drag_over_a_link_does_not_open_it(cx: &mut TestAppContext) {
    const LINK: &str = "[terms](https://example.com/terms)";
    let mut pages = three();
    pages[0] = json!({ "identifier": "one", "view": column(vec![label(LINK)]) });
    let mut scene = Scene::settled(cx, measured(tour(json!({}), pages, vec![])));
    let start = scene.at(LINK).origin + point(px(4.), px(8.));
    let end = scene.pull(start, &[(10., 0., 10)]);
    scene.release(end);
    assert_eq!(scene.urls(), [] as [&str; 0]);
    scene.wait(0.6);
    scene.click_at(end);
    assert_eq!(scene.urls(), ["https://example.com/terms"]);
}

#[gpui::test]
fn a_page_that_scrolls_still_swipes(cx: &mut TestAppContext) {
    let mut pages = three();
    let content = list(
        "vertical",
        vec![sized(json!("100%"), json!(3000), empty("#DDDDDD"))],
    );
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical", "view": content });
    pages[0] = json!({ "identifier": "one", "view": scroll });
    let mut scene = Scene::open(cx, measured(tour(json!({}), pages, vec![])));
    let start = scene.at("pages").center();
    scene.drag(start, point(px(-200.), px(0.)));
    assert_eq!(shown(&mut scene), ["two text"]);
}

#[gpui::test]
async fn a_page_gives_its_picture_up_between_two_windows(cx: &mut TestAppContext) {
    let host = Host {
        has_no_images: true,
        ..Host::default()
    };
    let layout = full(tour(json!({}), waits_for_a_picture(), vec![]));
    let mut scene = Scene::with(cx, layout, host, |_| {});
    scene.wait(29.);
    scene
        .change_window(|scene| scene.cx.executor().advance_clock(Duration::from_secs(2)))
        .await;
    assert_eq!(shown(&mut scene), ["one text"]);
    scene.wait(3.);
    assert_eq!(shown(&mut scene), ["two text"]);
}
