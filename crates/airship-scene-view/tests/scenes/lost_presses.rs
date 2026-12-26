//! A press on a page that something ends before the button comes up.

use gpui::{Modifiers, MouseButton, TestAppContext, WindowVisibility, point, px};
use serde_json::{Value, json};

use crate::pagers::{every_gesture, left_of, measured, reported, shown, three};
use crate::sample::*;
use crate::support::Scene;

/// A story with 2 s for each page, which stands still while it is held.
fn story() -> Value {
    let hold = json!([{
        "type": "hold", "identifier": "hold",
        "press_behavior": { "behaviors": ["pager_pause"] },
        "release_behavior": { "behaviors": ["pager_resume"] },
    }]);
    let pages = ["one", "two", "three"].map(|name| page(name, lasts(2.)));
    tour(json!({ "gestures": hold }), pages.into(), vec![])
}

/// `view` between two buttons, which take it away and bring it back.
fn with_switch(view: Value) -> Value {
    let when = json!({ "key": "off", "value": { "equals": true } });
    let visibility = json!({ "default": true, "invert_when_state_matches": when });
    let views = vec![
        sized(json!("100%"), json!(30), setter("hide", "off", json!(true))),
        sized(
            json!("100%"),
            json!(30),
            setter("show", "off", json!(false)),
        ),
        sized(
            json!("100%"),
            json!("100%"),
            merged(view, json!({ "visibility": visibility })),
        ),
    ];
    with_state(list("vertical", views))
}

/// Uses a button by key, so that the mouse stays as it is.
fn press_button(scene: &mut Scene<'_>, name: &str) {
    while scene.stop() != name {
        scene.press("tab");
    }
    scene.take_events();
    scene.press("enter");
}

/// Nobody hears of the end of such a hold, as in the Web SDK, but the story goes on.
#[gpui::test]
fn a_hold_ends_when_its_pager_goes(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, measured(with_switch(story())));
    let middle = scene.at("pages").center();
    scene.pull(middle, &[]);
    scene.wait(3.);
    assert_eq!(shown(&mut scene), ["one text"]);

    press_button(&mut scene, "hide label");
    assert!(!scene.has("pages"));
    assert_eq!(reported(&mut scene), ["hide"]);
    scene.release(middle);
    assert_eq!(reported(&mut scene), [] as [&str; 0]);

    press_button(&mut scene, "show label");
    scene.wait(2.);
    assert_eq!(shown(&mut scene), ["two text"]);
}

#[gpui::test]
fn a_press_on_a_pager_that_goes_becomes_nothing(cx: &mut TestAppContext) {
    for way in [&[][..], &[(-20., 0., 50), (-150., 0., 50)]] {
        let mut cx = cx.clone();
        let pager = tour(json!({ "gestures": every_gesture() }), three(), vec![]);
        let mut scene = Scene::settled(&mut cx, measured(with_switch(pager)));
        let middle = scene.at("pages").center();
        let end = scene.pull(middle, way);
        press_button(&mut scene, "hide label");
        press_button(&mut scene, "show label");
        scene.take_events();
        scene.wait(0.6);
        assert_eq!(left_of(&mut scene, "one text"), 0., "{way:?}");
        scene.release(end);
        scene.wait(0.6);
        assert_eq!(shown(&mut scene), ["one text"], "{way:?}");
        assert_eq!(reported(&mut scene), [] as [&str; 0], "{way:?}");
    }
}

/// The page around the pager moves on by itself.
#[gpui::test]
fn a_hold_ends_when_the_page_around_its_pager_goes(cx: &mut TestAppContext) {
    let inner = tour(json!({ "gestures": every_gesture() }), three(), vec![]);
    let first = merged(json!({ "identifier": "first", "view": inner }), lasts(2.));
    let last = json!({ "identifier": "last", "view": label("last text") });
    let outer = tour(json!({}), vec![first, last], vec![]);
    let mut scene = Scene::settled(cx, measured(outer));
    let middle = scene.at("one text").center() + point(px(0.), px(200.));
    scene.pull(middle, &[]);
    scene.wait(1.);
    assert_eq!(reported(&mut scene), [] as [&str; 0]);
    scene.wait(1.);
    assert!(scene.has("last text"));
    assert_eq!(reported(&mut scene), [] as [&str; 0]);
    scene.release(middle);
    assert_eq!(reported(&mut scene), [] as [&str; 0]);
}

/// The part of the app with the scene goes, or the window of the scene does.
#[gpui::test]
fn a_hold_ends_when_the_scene_is_not_on_the_page(cx: &mut TestAppContext) {
    for closes_window in [false, true] {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, measured(story()));
        let middle = scene.at("pages").center();
        scene.pull(middle, &[]);
        scene.wait(1.);
        scene.view.clone().update_in(scene.cx, |view, window, cx| {
            if closes_window {
                view.window_closed();
            } else {
                view.set_on_page(false, window, cx);
            }
        });
        scene.view.clone().update_in(scene.cx, |view, window, cx| {
            view.set_on_page(true, window, cx);
            cx.notify();
        });
        scene.cx.run_until_parked();
        assert_eq!(reported(&mut scene), ["hold"], "{closes_window}");
        scene.wait(2.);
        assert_eq!(shown(&mut scene), ["two text"], "{closes_window}");
        scene.release(middle);
        assert_eq!(reported(&mut scene), [] as [&str; 0], "{closes_window}");
    }
}

#[gpui::test]
fn a_scene_that_closes_reports_nothing_of_a_press(cx: &mut TestAppContext) {
    for seconds in [0.1, 1.] {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, measured(story()));
        let middle = scene.at("pages").center();
        scene.pull(middle, &[]);
        scene.wait(seconds);
        scene.press("escape");
        scene.wait(1.);
        assert!(scene.is_dismissed());
        scene.release(middle);
        assert_eq!(reported(&mut scene), [] as [&str; 0], "{seconds} s");
    }
}

/// Left of the window and above it. A drag goes on there, and a hold ends.
#[gpui::test]
fn a_release_outside_the_window_counts(cx: &mut TestAppContext) {
    let beside: &[(f32, f32, u64)] = &[(-20., 0., 60), (-200., 0., 60), (-2000., 0., 60)];
    let above: &[(f32, f32, u64)] = &[(0., 0., 900), (0., -2000., 60)];
    for (way, page, expected) in [(beside, "two text", "page"), (above, "one text", "hold")] {
        let mut cx = cx.clone();
        let pager = tour(json!({ "gestures": every_gesture() }), three(), vec![]);
        let mut scene = Scene::settled(&mut cx, measured(pager));
        let middle = scene.at("pages").center();
        let end = scene.pull(middle, way);
        scene.release(end);
        scene.wait(0.6);
        assert_eq!(shown(&mut scene), [page]);
        assert_eq!(reported(&mut scene), [expected]);
    }
}

#[gpui::test]
fn a_press_goes_on_when_the_window_loses_the_focus(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, measured(story()));
    let middle = scene.at("pages").center();
    scene.pull(middle, &[]);
    scene.wait(1.);
    scene.cx.deactivate_window();
    scene.wait(3.);
    assert_eq!(shown(&mut scene), ["one text"]);
    assert_eq!(reported(&mut scene), [] as [&str; 0]);
    scene.release(middle);
    assert_eq!(reported(&mut scene), ["hold"]);
    scene.wait(2.);
    assert_eq!(shown(&mut scene), ["two text"]);
}

#[gpui::test]
fn the_right_button_does_not_end_a_drag(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, measured(tour(json!({}), three(), vec![])));
    let middle = scene.at("pages").center();
    let at = scene.pull(middle, &[(-20., 0., 50), (-150., 0., 50)]);
    let none = Modifiers::none();
    scene.cx.simulate_mouse_down(at, MouseButton::Right, none);
    scene.cx.simulate_mouse_up(at, MouseButton::Right, none);
    let at = scene.pull_on(middle, &[(-160., 0., 100)]);
    assert_eq!(left_of(&mut scene, "one text"), -160.);
    scene.release(at);
    scene.wait(0.6);
    assert_eq!(shown(&mut scene), ["two text"]);
}

/// The button can come up while nobody draws the window, and nothing tells of that. In the Web SDK
/// such a hold goes on, and a story can stand still for ever.
#[gpui::test]
fn a_hold_ends_when_the_window_does_not_show(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, measured(story()));
    let middle = scene.at("pages").center();
    scene.pull(middle, &[]);
    scene.wait(1.);
    assert_eq!(reported(&mut scene), [] as [&str; 0]);
    scene
        .cx
        .simulate_visibility_change(WindowVisibility::Hidden);
    assert_eq!(reported(&mut scene), ["hold"]);
    scene.wait(5.);
    scene
        .cx
        .simulate_visibility_change(WindowVisibility::Visible);
    assert_eq!(shown(&mut scene), ["one text"]);
    scene.wait(1.5);
    assert_eq!(shown(&mut scene), ["two text"]);
    scene.release(middle);
    assert_eq!(reported(&mut scene), [] as [&str; 0]);
}
