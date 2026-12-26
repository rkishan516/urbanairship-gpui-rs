//! What a press on a page is for: the page, the thing under the pointer, or both.

use airship_layout::model::AirshipLayout;
use airship_scene_view::SceneViewEvent;
use gpui::{
    AnyView, Context, IntoElement, MouseButton, Pixels, Point, Render, TestAppContext, Window, div,
    point, prelude::*, px,
};
use serde_json::{Value, json};

use crate::banner::message;
use crate::pagers::{every_gesture, left_of, measured, reported, shown, three, turner};
use crate::sample::*;
use crate::support::{Host, Scene, layout};

/// Three pages. The first has `thing` in its lower 100 px.
fn pages_with(thing: Value) -> Vec<Value> {
    let rows = vec![
        sized(json!("100%"), json!(348), label("one text")),
        sized(json!("100%"), json!(100), thing),
    ];
    let mut pages = three();
    pages[0] = json!({ "identifier": "one", "view": list("vertical", rows) });
    pages
}

/// A form of pages that wait for every gesture.
fn form_of(pages: Vec<Value>) -> AirshipLayout {
    let pager = json!({ "gestures": every_gesture() });
    measured(json!({
        "type": "form_controller", "identifier": "survey", "submit": "submit_event",
        "view": tour(pager, pages, vec![]),
    }))
}

/// What moves before the button comes up: each time the place from the press on, and the
/// milliseconds that it takes to get there.
type Way = &'static [(f32, f32, u64)];

const SHORT: Way = &[(0., 0., 100)];
const LONG: Way = &[(0., 0., 500)];
const UP: Way = &[(0., -300., 100)];
/// The page follows it and goes back.
const SLOW_DRAG: Way = &[(-10., 0., 100), (-60., 0., 900)];

/// Presses on what is `aside` from the middle of `selector`, goes `way` and lets go. Returns how
/// far the first page was from its place by then, and what was reported.
fn press_on(
    scene: &mut Scene<'_>,
    (selector, aside): (&'static str, f32),
    way: Way,
) -> (f32, String) {
    let start = scene.at(selector).center() + point(px(aside), px(0.));
    press_at(scene, start, way)
}

fn press_at(scene: &mut Scene<'_>, start: Point<Pixels>, way: &[(f32, f32, u64)]) -> (f32, String) {
    scene.take_events();
    let end = scene.pull(start, way);
    let by = left_of(scene, "one text");
    scene.release(end);
    (by, reported(scene).join(" "))
}

fn number_score() -> Value {
    json!({
        "type": "score", "identifier": "rating",
        "style": {
            "type": "number_range", "start": 0, "end": 2, "spacing": 60, "bindings": bindings(),
        },
    })
}

fn switch() -> Value {
    json!({
        "type": "toggle", "identifier": "news", "content_description": "News",
        "style": {
            "type": "switch", "toggle_colors": { "on": hex("#00AA00"), "off": hex("#AAAAAA") },
        },
    })
}

fn player(kind: &str) -> Value {
    json!({
        "type": "media", "media_type": kind, "media_fit": "center_inside", "identifier": "clip",
        "url": "https://example.com/clip",
    })
}

#[gpui::test]
fn a_press_is_for_the_page_or_for_what_is_under_the_pointer(cx: &mut TestAppContext) {
    let set = json!({ "type": "set", "key": "a", "value": true });
    let handler = json!({ "event_handlers": [{ "type": "tap", "state_actions": [set] }] });
    let icon = json!({
        "type": "image_button", "identifier": "ok",
        "image": { "type": "icon", "icon": "close", "color": hex("#000000") },
    });
    let nested = json!({ "type": "button_layout", "identifier": "ok", "view": label("words") });
    let news = json!({ "type": "basic_toggle_layout", "identifier": "news", "view": label("It") });
    let sizes = json!({
        "type": "dropdown_input", "identifier": "size",
        "text_appearance": { "font_size": 14, "color": hex("#000000") },
        "options": { "type": "default", "options": [{ "reporting_value": "s", "label": "S" }] },
    });
    let page = json!({ "type": "web_view", "url": "https://example.com/page" });

    // What comes of a short press, a long one, a swipe up and a slow drag to the left.
    type Answers = [(f32, &'static str); 4];
    const PAGE: Answers = [(0., "tap"), (0., "hold"), (0., "up"), (-60., "")];
    const BUTTON: Answers = [(0., "ok"), (0., "hold ok"), (0., "up"), (-60., "")];
    const CONTROL: Answers = [(0., ""), (0., "hold"), (0., "up"), (-60., "")];
    const FIELD: Answers = [(0., ""), (0., "hold"), (0., "up"), (0., "hold")];
    const NOTHING: Answers = [(0., ""); 4];

    for (thing, place, answers) in [
        (label("words"), ("words", 0.), PAGE),
        (merged(label("words"), handler), ("words", 0.), PAGE),
        (button("ok", json!({})), ("ok", 0.), BUTTON),
        (icon, ("ok", 0.), BUTTON),
        (nested, ("words", 0.), BUTTON),
        // The first page has none before it, so this one is disabled.
        (turner("back", "pager_previous"), ("back", 0.), CONTROL),
        (switch(), ("news", 0.), CONTROL),
        (news, ("It", 0.), CONTROL),
        (number_score(), ("score-1", 0.), CONTROL),
        // Between two numbers.
        (number_score(), ("score-1", 52.), PAGE),
        (text_input("name", "text", json!({})), ("name", 0.), FIELD),
        (sizes, ("size", 0.), FIELD),
        // Beside the button that opens the video or the page in the browser.
        (player("video"), ("clip", 150.), PAGE),
        (player("youtube"), ("clip", 150.), NOTHING),
        (page, ("web_view", 150.), NOTHING),
    ] {
        let layout = form_of(pages_with(with_state(thing.clone())));
        for (way, answer) in [SHORT, LONG, UP, SLOW_DRAG].into_iter().zip(answers) {
            let mut cx = cx.clone();
            let mut scene = Scene::settled(&mut cx, layout.clone());
            let (by, reports) = press_on(&mut scene, place, way);
            assert_eq!((by, &*reports), answer, "{way:?} {thing}");
            assert_eq!(shown(&mut scene), ["one text"], "{way:?} {thing}");
        }
    }
}

#[gpui::test]
fn a_button_is_pressed_unless_the_press_turns_into_a_drag_of_the_page(cx: &mut TestAppContext) {
    let ways: [(Way, (f32, &str)); 6] = [
        (&[(3., 0., 100)], (0., "ok")),
        (&[(-7., 0., 100)], (0., "ok")),
        (&[(0., 25., 100)], (0., "ok")),
        (&[(-8., 0., 100)], (-8., "")),
        (&[(-8., 0., 100), (-2., 0., 300)], (-2., "")),
        (&[(-150., 0., 300)], (-150., "page")),
    ];
    for (way, answer) in ways {
        let mut cx = cx.clone();
        let layout = form_of(pages_with(button("ok", json!({}))));
        let mut scene = Scene::settled(&mut cx, layout);
        let (by, reports) = press_on(&mut scene, ("ok", 0.), way);
        assert_eq!((by, &*reports), answer, "{way:?}");
    }
}

#[gpui::test]
fn a_button_keeps_a_drag_that_can_turn_no_page(cx: &mut TestAppContext) {
    let pages = pages_with(button("ok", json!({})));
    for pager in [
        json!({ "type": "pager", "items": pages, "disable_swipe": true }),
        json!({ "type": "pager", "items": [pages[0]] }),
    ] {
        let mut cx = cx.clone();
        let view = json!({ "type": "pager_controller", "identifier": "tour", "view": pager });
        let mut scene = Scene::settled(&mut cx, measured(view));
        let (by, reports) = press_on(&mut scene, ("ok", 0.), &[(-60., 0., 300)]);
        assert_eq!((by, &*reports), (0., "ok"));
    }
}

#[gpui::test]
fn a_drag_of_the_page_changes_no_answer(cx: &mut TestAppContext) {
    let option = |kind: &str| {
        json!({
            "type": kind, "reporting_value": "a", "content_description": "News",
            "style": box_style(),
        })
    };
    let choices = json!({
        "type": "checkbox_controller", "identifier": "foods", "view": option("checkbox"),
    });
    let color = json!({
        "type": "radio_input_controller", "identifier": "color", "view": option("radio_input"),
    });
    for thing in [switch(), choices, color] {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, form_of(pages_with(thing.clone())));
        let is_on = |scene: &mut Scene<'_>| scene.named("News")["toggled"].clone();
        let off = is_on(&mut scene);
        let start = scene.at("pages").bottom_left() + point(px(216.), px(-50.));
        let end = scene.pull(start, &[(-10., 0., 100)]);
        assert_eq!(left_of(&mut scene, "one text"), -10., "{thing}");
        scene.release(end);
        assert_eq!(is_on(&mut scene), off, "{thing}");
        scene.wait(0.6);
        scene.click_at(start);
        assert_ne!(is_on(&mut scene), off, "{thing}");
    }
}

#[gpui::test]
fn a_hold_on_a_switch_turns_it(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, form_of(pages_with(switch())));
    let on_switch = scene.at("pages").bottom_left() + point(px(216.), px(-50.));
    assert_eq!(press_at(&mut scene, on_switch, LONG).1, "hold");
    assert_eq!(scene.named("News")["toggled"], "True");
}

/// The bar scrolls all the same. A drag to the side is for the bar alone.
#[gpui::test]
fn a_press_on_a_scroll_bar_is_one_on_the_page(cx: &mut TestAppContext) {
    let lines = (0..60).map(|line| label(&format!("line {line}")));
    let lines = [label("one text")].into_iter().chain(lines).collect();
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical", "view": column(lines) });
    let mut pages = three();
    pages[0] = json!({ "identifier": "one", "view": scroll });
    let far: Way = &[(-20., 0., 60), (-150., 0., 60), (-200., 0., 60)];
    for (from, way, expected) in [
        (100., SHORT, "tap"),
        (100., LONG, "hold"),
        (100., &[(0., 20., 100)], "tap"),
        (100., &[(-50., 0., 100)], ""),
        (100., far, ""),
        (400., UP, "up"),
        // The arrow at the end where the page already is.
        (8., SHORT, "tap"),
        (8., LONG, "hold"),
    ] {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, form_of(pages.clone()));
        let start = scene.at("scrollbar").origin + point(px(7.), px(from));
        assert_eq!(
            press_at(&mut scene, start, way),
            (0., expected.into()),
            "{way:?}"
        );
        scene.wait(0.6);
        assert!(scene.has("line 1"), "{way:?}");
    }
}

/// Measured with the Web SDK, where it is the same as a press on the text.
#[gpui::test]
fn a_press_on_the_scroll_bar_of_a_field_is_one_on_the_field(cx: &mut TestAppContext) {
    let rows = vec![
        sized(json!("100%"), json!(48), label("one text")),
        sized(
            json!("100%"),
            json!(400),
            text_input("notes", "text_multiline", json!({})),
        ),
    ];
    let mut pages = three();
    pages[0] = json!({ "identifier": "one", "view": list("vertical", rows) });
    let far: Way = &[(-20., 0., 60), (-150., 0., 60), (-200., 0., 60)];
    let ways = [
        (LONG, "hold"),
        (UP, "up"),
        (SHORT, ""),
        (&[(0., 20., 100)], ""),
        (far, ""),
    ];
    // The thumb, the track and the text.
    for (key, across) in [("ctrl-end", 7.), ("ctrl-home", 7.), ("ctrl-home", -100.)] {
        for (way, expected) in ways {
            let mut cx = cx.clone();
            let mut scene = Scene::settled(&mut cx, form_of(pages.clone()));
            scene.fill("notes", &["line"; 60].join("\n"));
            scene.press(key);
            scene.wait(0.3);
            let start = scene.at("scrollbar").origin + point(px(across), px(360.));
            assert_eq!(
                press_at(&mut scene, start, way),
                (0., expected.into()),
                "{key} {across} {way:?}"
            );
        }
    }
}

/// A banner over the lower part of the window that the user can drag out.
fn low_banner(pager: Value, pages: Vec<Value>) -> Value {
    banner("bottom", json!({}), tour(pager, pages, vec![]))
}

/// What a press on the middle of the banner reports.
fn press_banner(cx: &TestAppContext, banner: &Value, way: Way) -> String {
    let mut cx = cx.clone();
    let mut scene = Scene::settled(&mut cx, layout(banner));
    let middle = scene.at("panel").center();
    scene.take_events();
    let end = scene.pull(middle, way);
    scene.release(end);
    reported(&mut scene).join(" ")
}

/// The distances are those of the Web SDK. A banner takes the press once and for all.
#[gpui::test]
fn a_banner_that_is_dragged_takes_the_press_from_its_pages(cx: &mut TestAppContext) {
    let gestures = every_gesture();
    let some = json!({ "gestures": gestures });
    let fixed = json!({ "gestures": gestures, "disable_swipe": true });
    let mut banner = low_banner(some.clone(), three());
    banner["presentation"]["default_placement"]["swipe_to_dismiss"] = json!(false);
    assert_eq!(press_banner(cx, &banner, &[(0., 20., 60)]), "tap");
    let ways: [(&Value, Way, &str); 21] = [
        (&some, &[(0., 5., 60)], "tap"),
        (&some, &[(0., 7., 60)], "tap"),
        (&some, &[(0., -7., 60)], "tap"),
        (&some, &[(0., 7., 60), (0., 0., 60)], "tap"),
        (&some, &[(0., 7., 60), (0., 7., 600)], "hold"),
        (&some, &[(0., 8., 60)], ""),
        (&some, &[(0., -8., 60)], ""),
        (&some, &[(0., 8., 60), (0., 0., 60)], ""),
        (&some, &[(0., 20., 60)], ""),
        (&some, &[(0., 20., 60), (0., 0., 60)], ""),
        (&some, &[(0., 20., 60), (0., 20., 700)], ""),
        (&some, &[(0., 20., 60), (0., 0., 60), (0., 0., 600)], ""),
        (&some, &[(0., 0., 600), (0., 20., 60)], ""),
        (&some, UP, ""),
        // Whichever was first has the press.
        (&some, &[(0., 20., 60), (-150., 20., 60)], ""),
        (&some, &[(-150., 0., 60), (-150., 20., 60)], "page"),
        // To the side a banner goes nowhere.
        (&fixed, &[(7., 0., 60)], "tap"),
        (&fixed, &[(20., 0., 60)], "tap"),
        (&fixed, &[(29., 0., 60)], "tap"),
        (&fixed, &[(0., 0., 600), (20., 0., 60)], "hold"),
        (&fixed, &[(0., 20., 60)], ""),
    ];
    let mut wrong = Vec::new();
    for (pager, way, expected) in ways {
        let reports = press_banner(cx, &low_banner(pager.clone(), three()), way);
        if reports != expected {
            wrong.push(format!("{way:?}: {reports}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The Web SDK runs nothing of the release. The one difference is that it leaves a story still for
/// ever that the hold has paused.
#[gpui::test]
fn a_story_goes_on_when_its_banner_takes_the_press(cx: &mut TestAppContext) {
    let resume = json!({ "type": "pager_playback", "command": "resume" });
    let set =
        json!({ "type": "state_action", "action": { "type": "set", "key": "a", "value": 1 } });
    let act = json!({ "type": "airship_action", "actions": { "a": 1 } });
    let next = json!({ "type": "pager_step_navigation", "direction": "next" });
    let outcomes = json!([resume, act, set, next, { "type": "dismiss" }]);
    let behaviors = |names: Value| json!({ "behaviors": names });
    let (pause, none) = (json!(["pager_pause"]), json!([]));
    for (press, release, is_still, goes_on) in [
        (&pause, behaviors(json!(["pager_resume"])), false, true),
        (
            &pause,
            behaviors(json!(["pager_toggle_pause"])),
            false,
            true,
        ),
        (
            &pause,
            behaviors(json!(["pager_resume", "pager_next"])),
            false,
            true,
        ),
        (
            &pause,
            behaviors(json!(["pager_resume", "dismiss"])),
            false,
            true,
        ),
        (&pause, json!({ "outcomes": outcomes }), false, false),
        (&pause, behaviors(json!(["pager_next"])), false, false),
        (&pause, behaviors(json!(["dismiss"])), false, false),
        // This hold has not paused it.
        (&none, behaviors(json!(["pager_pause"])), false, true),
        (&none, behaviors(json!(["pager_toggle_pause"])), false, true),
        (&none, behaviors(json!(["pager_resume"])), true, false),
        (&pause, behaviors(json!(["pager_resume"])), true, false),
    ] {
        let mut cx = cx.clone();
        let hold = json!([{
            "type": "hold", "identifier": "hold",
            "press_behavior": { "behaviors": press },
            "release_behavior": release,
        }]);
        let pages = ["one", "two", "three"].map(|name| page(name, lasts(2.)));
        let still = button("still", json!({ "button_click": ["pager_pause"] }));
        let story = tour(json!({ "gestures": hold }), pages.into(), vec![still]);
        let mut scene = Scene::settled(&mut cx, layout(&banner("bottom", json!({}), story)));
        let middle = scene.at("panel").center();
        if is_still {
            scene.click("still");
        }
        scene.take_events();
        let end = scene.pull(middle, &[(0., 0., 600), (0., 20., 60)]);
        scene.release(end);
        let events = scene.take_events().into_iter();
        let told = events.filter(|it| {
            !matches!(it, SceneViewEvent::Report { report, .. }
                if report.event_type() != "in_app_gesture")
        });
        let what = format!("{press} {release}, still: {is_still}");
        assert_eq!(told.count(), 0, "{what}");
        scene.wait(2.);
        assert!(!scene.is_dismissed(), "{what}");
        let on = if goes_on { "two text" } else { "one text" };
        assert_eq!(shown(&mut scene), [on], "{what}");
    }
}

/// The distances are those of the Web SDK. Nothing on a banner is tapped by a drag that moves it,
/// and a drag from a text field or a dropdown is for that alone.
#[gpui::test]
fn a_banner_can_be_dragged_by_what_is_on_it(cx: &mut TestAppContext) {
    let sizes = json!({
        "type": "dropdown_input", "identifier": "size",
        "text_appearance": { "font_size": 14, "color": hex("#000000") },
        "options": { "type": "default", "options": [{ "reporting_value": "s", "label": "S" }] },
    });
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum End {
        Tap,
        Stay,
        Gone,
    }
    use End::{Gone, Stay, Tap};
    let ways: [(Way, [End; 2]); 9] = [
        (&[(0., 0., 60)], [Tap, Tap]),
        (&[(0., 7., 60)], [Tap, Tap]),
        (&[(0., -7., 60)], [Tap, Tap]),
        (&[(0., 8., 60)], [Stay, Stay]),
        (&[(0., -8., 60)], [Stay, Stay]),
        (&[(0., 20., 60)], [Stay, Stay]),
        (&[(0., 20., 60), (0., 0., 60)], [Stay, Stay]),
        (&[(0., 60., 60)], [Gone, Gone]),
        // To the side the drag is for the pages, if there are any.
        (&[(20., 0., 60)], [Tap, Stay]),
    ];
    let mut wrong = Vec::new();
    for (name, thing, is_field) in [
        (
            "button",
            button("ok", json!({ "actions": { "ok": true } })),
            false,
        ),
        ("switch", switch(), false),
        ("score", number_score(), false),
        ("text", text_input("name", "text", json!({})), true),
        ("dropdown", sizes, true),
    ] {
        for (has_pages, is_tappable) in [(false, false), (true, false), (false, true)] {
            for (way, ends) in ways {
                let mut cx = cx.clone();
                let mut pages = three();
                let view = list(
                    "vertical",
                    vec![sized(json!("100%"), json!("100%"), thing.clone())],
                );
                pages[0] = json!({ "identifier": "one", "view": view });
                let content = if has_pages {
                    tour(json!({}), pages, vec![])
                } else {
                    view
                };
                let form = json!({
                    "type": "form_controller", "identifier": "survey", "submit": "submit_event",
                    "view": content,
                });
                let mut banner = layout(&banner("bottom", json!({}), form));
                if is_tappable {
                    banner.legacy = message(json!({ "actions": { "tapped": true } })).legacy;
                }
                let mut scene = Scene::settled(&mut cx, banner);
                let at = match name {
                    "button" => scene.at("ok").center(),
                    "score" => scene.at("score-1").center(),
                    _ => scene.at("panel").center(),
                };
                let is_on = |scene: &mut Scene<'_>| match name {
                    "switch" => scene.named("News")["toggled"].clone(),
                    "score" => scene.named("1").clone(),
                    _ => Value::Null,
                };
                let before = is_on(&mut scene);
                scene.take_events();
                let end = scene.pull(at, way);
                scene.release(end);
                scene.wait(0.6);
                let is_gone = scene.is_dismissed();
                let after = if is_gone {
                    before.clone()
                } else {
                    is_on(&mut scene)
                };
                let events = scene.take_events().into_iter();
                let actions = events.filter_map(|it| match it {
                    SceneViewEvent::RunActions { actions, .. } => Some(Value::Object(actions)),
                    _ => None,
                });
                let actions: Vec<_> = actions.collect();
                assert!(
                    !actions.contains(&json!({ "tapped": true })),
                    "{name} {way:?}"
                );
                let acts = !actions.is_empty();
                let end = match (is_gone, acts || before != after) {
                    (true, false) => Gone,
                    (false, true) => Tap,
                    (false, false) => Stay,
                    (true, true) => panic!("{name} {way:?}: both"),
                };
                let expected = if is_field {
                    Stay
                } else {
                    ends[usize::from(has_pages)]
                };
                if end != expected {
                    wrong.push(format!(
                        "{name}, pages: {has_pages}, tappable: {is_tappable}, {way:?}: {end:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[gpui::test]
fn no_link_opens_when_its_banner_takes_the_press(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    let some = json!({ "gestures": every_gesture() });
    let fixed = json!({ "gestures": every_gesture(), "disable_swipe": true });
    let ways: [(&Value, Way, bool); 11] = [
        (&some, &[(0., 0., 60)], true),
        (&some, &[(0., 6., 60)], true),
        (&some, &[(0., 7., 60), (0., 0., 60)], true),
        (&some, &[(7., 0., 60)], true),
        (&fixed, &[(20., 0., 60)], true),
        (&some, &[(0., 8., 60)], false),
        (&some, &[(0., 12., 60)], false),
        (&some, &[(0., 20., 60)], false),
        (&some, &[(0., 8., 60), (0., 0., 60)], false),
        (&some, &[(0., 20., 60), (0., 0., 60)], false),
        (&some, &[(0., 20., 60), (0., 5., 60)], false),
    ];
    for (pager, way, opens) in ways {
        let mut cx = cx.clone();
        let mut pages = three();
        let words = vec![label(LINKED), label("one text")];
        pages[0] = json!({ "identifier": "one", "view": column(words) });
        let mut scene = Scene::settled(&mut cx, layout(&low_banner(pager.clone(), pages)));
        let start = scene.at(LINKED).origin + point(px(4.), px(8.));
        let answer = press_link(&mut scene, start, way);
        if answer != (opens, String::new()) {
            wrong.push(format!("{way:?}: {answer:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[gpui::test]
fn a_banner_stays_while_its_pages_turn(cx: &mut TestAppContext) {
    for pager in [json!({}), json!({ "gestures": every_gesture() })] {
        let mut cx = cx.clone();
        let banner = banner("bottom", json!({}), tour(pager.clone(), three(), vec![]));
        let mut scene = Scene::settled(&mut cx, layout(&banner));
        let panel = scene.at("panel");
        scene.drag(panel.center(), point(px(-150.), px(0.)));
        scene.wait(0.6);
        assert_eq!(shown(&mut scene), ["two text"], "{pager}");
        scene.click_at(panel.center());
        scene.wait(0.6);
        assert_eq!(scene.at("panel"), panel, "{pager}");
        // The banner and its pages follow one drag, each its own way.
        scene.drag(panel.center(), point(px(-150.), px(20.)));
        assert_eq!(scene.at("panel").top(), panel.top() + px(20.), "{pager}");
        assert_eq!(shown(&mut scene), ["three text"], "{pager}");
        assert_eq!(scene.at("panel"), panel, "{pager}");
        scene.drag(panel.center(), point(px(100.), px(60.)));
        scene.wait(0.6);
        assert!(scene.is_dismissed(), "{pager}");
    }
}

/// A view of the app that may keep a press to itself.
struct Map {
    keeps_presses: bool,
}

impl Render for Map {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let map = div().size_full();
        map.when(self.keeps_presses, |map| {
            map.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
    }
}

#[gpui::test]
fn a_view_of_the_app_can_keep_a_press_from_the_page(cx: &mut TestAppContext) {
    for (keeps_presses, tap, drag) in [(false, "tap", -60.), (true, "", 0.)] {
        let mut cx = cx.clone();
        let host = Host {
            custom_view: Some("map"),
            host_view: Some(Box::new(move |_, _, cx| {
                Some(AnyView::from(cx.new(|_| Map { keeps_presses })))
            })),
            ..Host::default()
        };
        let map = json!({ "type": "custom_view", "name": "map", "properties": {} });
        let mut scene = Scene::with(&mut cx, form_of(pages_with(map)), host, |_| {});
        scene.wait(0.5);
        for (way, answer) in [(SHORT, (0., tap)), (SLOW_DRAG, (drag, ""))] {
            let (by, reports) = press_on(&mut scene, ("map", 0.), way);
            assert_eq!((by, &*reports), answer);
        }
    }
}

/// A tap is for what the button comes up on, as in a browser.
#[gpui::test]
fn a_tap_counts_where_it_ends(cx: &mut TestAppContext) {
    // From 8 px beside the button to 8 px inside of it, and back.
    let ways: [(f32, Way, &str); 2] = [
        (-8., &[(0., 16., 100)], ""),
        (8., &[(0., -16., 100)], "tap"),
    ];
    for (from, way, expected) in ways {
        let mut cx = cx.clone();
        let layout = form_of(pages_with(button("ok", json!({}))));
        let mut scene = Scene::settled(&mut cx, layout);
        let start = scene.at("ok").origin + point(px(100.), px(from));
        assert_eq!(press_at(&mut scene, start, way).1, expected, "from {from}");
    }
}

/// Three pages with `cover` over them, 60 px high and 40 px above their lower end.
fn covered(cover: Value) -> AirshipLayout {
    let pager = json!({ "type": "pager", "items": three(), "gestures": every_gesture() });
    let item = |height: Value, bottom: f32, view: Value| {
        json!({
            "position": { "horizontal": "center", "vertical": "bottom" },
            "size": { "width": "100%", "height": height }, "margin": { "bottom": bottom },
            "view": view,
        })
    };
    measured(json!({
        "type": "pager_controller", "identifier": "tour",
        "view": {
            "type": "container",
            "items": [item(json!("100%"), 0., pager), item(json!(60), 40., cover)],
        },
    }))
}

#[gpui::test]
fn what_lies_over_the_pages_keeps_a_press_from_them(cx: &mut TestAppContext) {
    let dots = json!({ "type": "pager_indicator", "spacing": 4, "bindings": bindings() });
    let bars = json!({
        "type": "story_indicator", "source": { "type": "pager" },
        "style": {
            "type": "linear_progress", "direction": "horizontal", "sizing": "equal", "spacing": 4,
            "progress_color": hex("#000000"), "track_color": hex("#AAAAAA"),
        },
    });
    let clear = json!({ "type": "empty_view" });
    let nested = json!({ "type": "container", "items": [] });
    let close = || button("close", json!({}));
    const FAR_DRAG: Way = &[(-150., 0., 300)];
    for (cover, press) in [
        (dots, ""),
        (bars, ""),
        (label("words"), ""),
        (clear, ""),
        (nested, ""),
        (close(), "close"),
    ] {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, covered(cover.clone()));
        let middle = scene.at("pages").bottom_left() + point(px(216.), px(-70.));
        for (way, expected) in [(SHORT, press), (LONG, press), (UP, ""), (FAR_DRAG, press)] {
            let (by, reports) = press_at(&mut scene, middle, way);
            assert_eq!((by, &*reports), (0., expected), "{way:?} {cover}");
        }
    }
    // The page has the press beside the cover, and a drag goes on over it.
    let ways: [(f32, Way, (f32, &str)); 5] = [
        (-20., SHORT, (0., "tap")),
        (-108., SHORT, (0., "tap")),
        (-108., &[(0., 16., 100)], (0., "")),
        (-92., &[(0., -16., 100)], (0., "")),
        (-108., &[(-10., 0., 100), (-60., 16., 900)], (-60., "")),
    ];
    for (from, way, answer) in ways {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, covered(close()));
        let start = scene.at("pages").bottom_left() + point(px(216.), px(from));
        let (by, reports) = press_at(&mut scene, start, way);
        assert_eq!((by, &*reports), answer, "{from} {way:?}");
    }
}

#[gpui::test]
fn a_drag_from_a_link_leaves_it_as_it_was(cx: &mut TestAppContext) {
    const LINK: &str = "[terms](https://example.com/terms)";
    let mut pages = three();
    pages[0] = json!({ "identifier": "one", "view": column(vec![label(LINK), label("aside")]) });
    let mut scene = Scene::settled(cx, form_of(pages));
    let on_link = scene.at(LINK).origin + point(px(10.), px(8.));
    let end = scene.pull(on_link, &[(10., 0., 100)]);
    scene.release(end);
    scene.wait(0.6);
    let beside = scene.at("aside").origin + point(px(10.), px(8.));
    scene.pull(beside, &[]);
    scene.release(on_link);
    assert_eq!(scene.urls(), [] as [&str; 0]);
}

const LINKED: &str = "[terms](https://example.com/terms)";

/// `count` pages. The first has a link above its words.
fn linked(pager: Value, count: usize) -> AirshipLayout {
    let mut pages = three();
    pages.truncate(count);
    let words = vec![label(LINKED), label("one text")];
    pages[0] = json!({ "identifier": "one", "view": column(words) });
    measured(tour(pager, pages, vec![]))
}

/// Whether the press opens a link, and what it reports.
fn press_link(
    scene: &mut Scene<'_>,
    start: Point<Pixels>,
    way: &[(f32, f32, u64)],
) -> (bool, String) {
    scene.take_events();
    let end = scene.pull(start, way);
    scene.release(end);
    (scene.has_opened_url(), reported(scene).join(" "))
}

#[gpui::test]
fn a_link_opens_up_to_where_a_drag_of_the_page_begins(cx: &mut TestAppContext) {
    let gestures = every_gesture();
    let some = || json!({ "gestures": gestures });
    let fixed = json!({ "gestures": gestures, "disable_swipe": true });
    for (pager, count, opens_up_to) in [
        (some(), 3, 7.),
        (json!({}), 3, 7.),
        // No page can be dragged, and no link either.
        (fixed, 3, 20.),
        (some(), 1, 20.),
        // Nothing waits for a press, so the browser drags the link.
        (json!({}), 1, 3.),
    ] {
        for by in [0., 3., 4., 7., 9., 20.] {
            let mut cx = cx.clone();
            let mut scene = Scene::settled(&mut cx, linked(pager.clone(), count));
            let start = scene.at(LINKED).origin + point(px(4.), px(8.));
            let (opens, reports) =
                press_link(&mut scene, start, &[(by / 2., 0., 50), (by, 0., 50)]);
            let what = format!("{by} px, {count} pages, {pager}");
            assert_eq!((opens, &*reports), (by <= opens_up_to, ""), "{what}");
        }
    }
}

#[gpui::test]
fn a_press_that_ends_on_a_link_does_not_tap_the_page(cx: &mut TestAppContext) {
    // From inside the link to 3 px below it, and back.
    let ways: [(f32, Way, &str); 3] = [
        (-3., &[(0., 6., 100)], "tap"),
        (3., &[(0., -6., 100)], ""),
        (-3., LONG, "hold"),
    ];
    for (from, way, expected) in ways {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, linked(json!({ "gestures": every_gesture() }), 3));
        let start = scene.at(LINKED).bottom_left() + point(px(10.), px(from));
        let (opens, reports) = press_link(&mut scene, start, way);
        assert_eq!((opens, &*reports), (way == LONG, expected), "from {from}");
    }
}

/// The browser has no box to move while the pager is switched off, so nothing slides afterwards.
#[gpui::test]
fn a_pager_that_turned_while_it_was_hidden_is_in_place_at_once(cx: &mut TestAppContext) {
    for is_hidden in [true, false] {
        let mut pages = three();
        let rows = vec![
            sized(json!("100%"), json!(300), label("two text")),
            sized(json!("100%"), json!(40), button("inner", json!({}))),
        ];
        pages[1] = json!({ "identifier": "two", "view": list("vertical", rows) });
        let when = json!({ "key": "off", "value": { "equals": true } });
        let pager = json!({
            "visibility": { "default": true, "invert_when_state_matches": when },
        });
        let below = vec![
            setter("hide", "off", json!(is_hidden)),
            setter("show", "off", json!(false)),
            turner("next", "pager_next"),
        ];
        let layout = measured(with_state(tour(pager, pages, below)));
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, layout);
        scene.click("hide");
        scene.wait(0.2);
        assert_eq!(scene.has("one text"), !is_hidden);
        if is_hidden {
            scene.click("next");
            scene.wait(1.);
            scene.click("show");
        } else {
            scene.click("next");
        }
        scene.take_events();
        let is_in_place = left_of(&mut scene, "two text") == 0.;
        scene.click("inner");
        let is_taken = reported(&mut scene).join(" ").contains("inner");
        assert_eq!((is_in_place, is_taken), (is_hidden, is_hidden));
        scene.wait(0.7);
        assert_eq!(left_of(&mut scene, "two text"), 0.);
        scene.click("inner");
        assert!(reported(&mut scene).join(" ").contains("inner"));
    }
}
