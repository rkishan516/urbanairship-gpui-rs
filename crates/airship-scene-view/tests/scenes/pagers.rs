//! Pages, and all the ways to turn them.

use airship_layout::environment::LayoutDirection;
use airship_scene_view::SceneViewEvent;
use gpui::{TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, Scene, full};

fn three() -> Vec<Value> {
    ["one", "two", "three"]
        .map(|name| page(name, json!({})))
        .into()
}

fn turner(identifier: &str, behavior: &str) -> Value {
    button(
        identifier,
        json!({ "button_click": [behavior], "enabled": [behavior] }),
    )
}

/// The page that stands in the pager, once nothing moves.
fn shown(scene: &mut Scene<'_>) -> Vec<&'static str> {
    scene.wait(0.4);
    let pages = scene.at("pages");
    ["one text", "two text", "three text"]
        .into_iter()
        .filter(|name| scene.has(name) && scene.at(name).left() == pages.left())
        .collect()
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
fn a_page_slides_in_beside_the_one_that_leaves(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        full(tour(json!({}), three(), vec![turner("next", "pager_next")])),
    );
    scene.click("next");
    scene.wait(0.1);
    let leaving = scene.at("one text");
    let coming = scene.at("two text");
    let width = scene.at("pages").size.width;
    assert!(leaving.left() < px(0.) && coming.left() > px(0.));
    let distance = coming.left() - leaving.left();
    assert!(
        (distance - width).abs() < px(1.),
        "{distance:?} of {width:?}"
    );
    assert_eq!(shown(&mut scene), ["two text"]);
}

#[gpui::test]
fn a_drag_turns_the_page_or_springs_back(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(tour(json!({}), three(), vec![])));
    let start = scene.at("pages").center();
    scene.reports();

    scene.start_drag(start, point(px(-40.), px(0.)));
    assert_eq!(
        scene.at("one text").left(),
        px(-40.),
        "it follows the pointer"
    );
    let width = scene.at("pages").size.width;
    assert_eq!(scene.at("two text").left(), width - px(40.));
    scene.release(start + point(px(-40.), px(0.)));
    assert_eq!(shown(&mut scene), ["one text"]);
    assert_eq!(page_swipes(&mut scene), 0);

    scene.drag(start, point(px(-200.), px(10.)));
    assert_eq!(shown(&mut scene), ["two text"]);
    scene.drag(start, point(px(200.), px(0.)));
    assert_eq!(shown(&mut scene), ["one text"]);
    assert_eq!(page_swipes(&mut scene), 2);
    scene.drag(start, point(px(300.), px(0.)));
    assert_eq!(
        shown(&mut scene),
        ["one text"],
        "there is nothing before it"
    );
}

#[gpui::test]
fn right_to_left_mirrors_the_pages(cx: &mut TestAppContext) {
    let layout = full(tour(json!({}), three(), vec![]));
    let mut scene = Scene::with(cx, layout, Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    let start = scene.at("pages").center();
    scene.drag(start, point(px(200.), px(0.)));
    assert_eq!(shown(&mut scene), ["two text"]);
    scene.press("right");
    assert_eq!(shown(&mut scene), ["one text"]);
}

#[gpui::test]
fn arrow_keys_and_the_wheel_turn_the_pages(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(tour(json!({}), three(), vec![])));
    scene.press("tab right right");
    assert_eq!(shown(&mut scene), ["three text"]);
    scene.press("left");
    assert_eq!(shown(&mut scene), ["two text"]);
    let middle = scene.at("pages").center();
    for _ in 0..5 {
        scene.wheel(middle, point(px(30.), px(2.)));
    }
    assert_eq!(shown(&mut scene), ["one text"]);
}

#[gpui::test]
fn a_button_that_ends_with_the_pages_keeps_its_place(cx: &mut TestAppContext) {
    let buttons = vec![turner("next", "pager_next"), button("more", json!({}))];
    let mut scene = Scene::open(cx, full(tour(json!({}), three(), buttons)));
    scene.press("tab tab enter enter");
    assert_eq!(shown(&mut scene), ["three text"]);
    scene.press("tab");
    assert_eq!(scene.focused(), "more label");
}

#[gpui::test]
fn a_pager_can_forbid_swipes(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        full(tour(json!({ "disable_swipe": true }), three(), vec![])),
    );
    let start = scene.at("pages").center();
    scene.drag(start, point(px(-200.), px(0.)));
    scene.press("tab right");
    assert_eq!(shown(&mut scene), ["one text"]);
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
    scene.press("right");
    assert_eq!(shown(&mut scene), ["two text"], "and by keyboard");
}

#[gpui::test]
fn a_story_stands_still_while_it_is_held(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(story()));
    let middle = scene.at("pages").center();
    scene.start_drag(middle, point(px(0.), px(0.)));
    scene.wait(5.);
    assert_eq!(shown(&mut scene), ["one text"]);
    scene.release(middle);
    scene.wait(2.);
    assert_eq!(shown(&mut scene), ["two text"]);
}

/// The key that comes up goes to whatever has the keyboard by then.
#[gpui::test]
fn a_held_story_goes_on_when_the_keyboard_moves_away(cx: &mut TestAppContext) {
    let hold = |scene: &mut Scene<'_>| {
        scene.press("tab");
        scene.cx.simulate_keystrokes("space");
        scene.wait(5.);
        assert_eq!(shown(scene), ["one text"]);
    };
    let view = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(300), story()),
            sized(json!("100%"), json!(30), button("more", json!({}))),
        ],
    );
    let mut other = cx.clone();
    let mut scene = Scene::open(&mut other, full(view));
    hold(&mut scene);
    scene.press("tab");
    assert_eq!(scene.focused(), "more label");
    scene.wait(2.);
    assert_eq!(shown(&mut scene), ["two text"]);

    let mut scene = Scene::open(cx, full(story()));
    hold(&mut scene);
    scene.cx.deactivate_window();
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
    let layout = full(tour(json!({}), waits_for_a_picture(), vec![]));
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
    let mut scene = Scene::open(cx, full(story()));
    let middle = scene.at("pages").center();
    scene.drag(middle, point(px(0.), px(120.)));
    scene.wait(0.5);
    assert!(scene.is_dismissed());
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
fn a_control_on_a_page_keeps_its_press(cx: &mut TestAppContext) {
    let first = json!({
        "identifier": "one",
        "view": list("vertical", vec![sized(json!(300), json!(200), setter("tick", "a", json!(1)))]),
    });
    let mut pages = three();
    pages[0] = first;
    let mut scene = Scene::open(cx, full(with_state(tour(json!({}), pages, vec![]))));
    let start = scene.at("tick").center();
    scene.drag(start, point(px(-200.), px(0.)));
    scene.wait(0.4);
    assert!(scene.has("tick"));
    assert!(!scene.has("two text"));
}

#[gpui::test]
fn dots_and_names_say_which_page_it_is(cx: &mut TestAppContext) {
    let dots = json!({
        "type": "pager_indicator", "spacing": 4, "bindings": bindings(),
    });
    let mut scene = Scene::open(cx, full(tour(json!({}), three(), vec![dots])));
    assert!(scene.names_of("Group").contains(&"1 / 3".to_owned()));
    scene.press("tab right");
    scene.wait(0.4);
    let names = scene.names_of("Group");
    assert!(names.contains(&"2 / 3".to_owned()), "{names:?}");
}

#[gpui::test]
fn reports_say_on_which_page_they_happened(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        full(tour(json!({}), three(), vec![button("ok", json!({}))])),
    );
    scene.press("tab right");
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
fn focus_stays_where_the_user_turns_pages(cx: &mut TestAppContext) {
    let first = json!({ "identifier": "one", "view": turner("start", "pager_next") });
    let mut pages = three();
    pages[0] = first;
    let mut scene = Scene::open(
        cx,
        full(tour(json!({}), pages, vec![turner("next", "pager_next")])),
    );
    // The button on the page leaves with it, so the pager gets the next key.
    scene.press("tab tab enter");
    assert_eq!(shown(&mut scene), ["two text"]);
    scene.press("right");
    assert_eq!(shown(&mut scene), ["three text"]);
    scene.press("left left tab tab enter enter");
    assert_eq!(
        shown(&mut scene),
        ["three text"],
        "a button that stays keeps focus"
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
fn a_page_that_scrolls_still_swipes(cx: &mut TestAppContext) {
    let mut pages = three();
    let content = list(
        "vertical",
        vec![sized(json!("100%"), json!(3000), empty("#DDDDDD"))],
    );
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical", "view": content });
    pages[0] = json!({ "identifier": "one", "view": scroll });
    let mut scene = Scene::open(cx, full(tour(json!({}), pages, vec![])));
    let start = scene.at("pages").center();
    scene.drag(start, point(px(-200.), px(0.)));
    assert_eq!(shown(&mut scene), ["two text"]);
}
