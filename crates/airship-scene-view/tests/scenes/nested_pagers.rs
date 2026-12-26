//! A pager on a page of another one, as measured in the Web SDK.

use airship_layout::environment::LayoutDirection;
use airship_scene_view::SceneViewEvent;
use gpui::{Pixels, Point, TestAppContext, point, px};
use serde_json::{Value, json};

use crate::pagers::{every_gesture, measured, reported};
use crate::sample::*;
use crate::support::{Host, Scene};

/// Every gesture, with a letter before its name that tells the pagers apart.
fn gestures_of(pager: &str) -> Value {
    let mut gestures = every_gesture();
    for gesture in gestures.as_array_mut().unwrap() {
        let name = gesture["identifier"].as_str().unwrap();
        gesture["identifier"] = json!(format!("{pager}-{name}"));
    }
    json!({ "gestures": gestures })
}

fn pages(names: &[&str]) -> Vec<Value> {
    names.iter().map(|name| page(name, json!({}))).collect()
}

/// `view` is the first page of a pager with two.
fn around(outer: Value, mut view: Value) -> Value {
    view["identifier"] = json!("inner tour");
    let first = json!({ "identifier": "inner", "view": view });
    tour(outer, vec![first, page("two", json!({}))], vec![])
}

/// `view` is the page between two others.
fn between(mut view: Value) -> Value {
    view["identifier"] = json!("inner tour");
    let middle = json!({ "identifier": "inner", "view": view });
    let pages = vec![page("zero", json!({})), middle, page("two", json!({}))];
    tour(json!({}), pages, vec![])
}

/// What the drag began on does not matter to the pager around the one that was dragged.
#[gpui::test]
fn a_drag_from_a_button_is_a_tap_for_the_pager_around(cx: &mut TestAppContext) {
    let ok = json!({ "identifier": "in1", "view": button("ok", json!({})) });
    let inner = tour(json!({}), vec![ok, page("in2", json!({}))], vec![]);
    let mut scene = Scene::settled(cx, measured(around(gestures_of("o"), inner)));
    let start = scene.at("ok").center();
    let end = scene.pull(start, &[(-12., 0., 60)]);
    scene.release(end);
    assert_eq!(reported(&mut scene), ["o-tap"]);
}

/// The words of every page that is in view.
fn in_view(scene: &mut Scene<'_>) -> Vec<&'static str> {
    let texts = ["zero text", "in1 text", "in2 text", "in3 text", "two text"];
    texts.into_iter().filter(|it| scene.has(it)).collect()
}

/// A place on the pages that has no words.
fn blank(scene: &mut Scene<'_>) -> Point<Pixels> {
    scene.at("panel").center()
}

/// Drags the page by 200 px and waits until everything stands still.
fn drag(scene: &mut Scene<'_>, to: f32) -> Vec<&'static str> {
    let start = blank(scene);
    let end = scene.pull(start, &[(to * 20., 0., 60), (to * 200., 0., 60)]);
    scene.release(end);
    scene.wait(0.6);
    in_view(scene)
}

const LEFT: f32 = -1.;
const RIGHT: f32 = 1.;

#[gpui::test]
fn every_pager_under_the_pointer_judges_the_press(cx: &mut TestAppContext) {
    const TWO: &[&str] = &["in1", "in2"];
    const ONE: &[&str] = &["in1"];
    let (inner, outer) = (gestures_of("i"), gestures_of("o"));
    let none = json!({});
    for (inner, names, outer, way, expected) in [
        (&inner, TWO, &outer, &[(0., 0., 100)][..], "i-tap o-tap"),
        (&inner, TWO, &outer, &[(0., 0., 500)], "i-hold o-hold"),
        (&inner, TWO, &outer, &[(0., -200., 100)], "i-up o-up"),
        (&none, TWO, &outer, &[(0., 0., 100)], "o-tap"),
        (&none, TWO, &outer, &[(0., 0., 500)], "o-hold"),
        (&none, TWO, &outer, &[(0., -200., 100)], "o-up"),
        (&inner, TWO, &none, &[(0., 0., 100)], "i-tap"),
        (&inner, ONE, &outer, &[(0., 0., 100)], "i-tap o-tap"),
        // The inner pager drags. That is no tap and no hold of its own.
        (&inner, TWO, &outer, &[(-12., 0., 60)], "o-tap"),
        (
            &inner,
            TWO,
            &outer,
            &[(-15., 0., 60), (-20., 0., 800)],
            "o-hold",
        ),
        // The outer pager drags, and the release is not for what is on its page.
        (&inner, ONE, &outer, &[(-12., 0., 60)], ""),
        (
            &inner,
            ONE,
            &outer,
            &[(-15., 0., 60), (-20., 0., 800)],
            "i-hold",
        ),
        // The hold is there before the drag.
        (
            &inner,
            TWO,
            &outer,
            &[(0., 0., 700), (-200., 0., 60)],
            "page i-hold o-hold",
        ),
    ] {
        let mut cx = cx.clone();
        let view = tour(inner.clone(), pages(names), vec![]);
        let gestures = &inner["gestures"];
        let mut scene = Scene::settled(&mut cx, measured(around(outer.clone(), view)));
        scene.take_events();
        // The swipe goes at least 250 px, so it begins low.
        let start = blank(&mut scene) + point(px(0.), px(150.));
        let way: Vec<_> = way.iter().map(|&(x, y, ms)| (x, y * 1.5, ms)).collect();
        let end = scene.pull(start, &way);
        scene.release(end);
        assert_eq!(
            reported(&mut scene).join(" "),
            expected,
            "{names:?} {gestures} {way:?}"
        );
    }
}

/// The outer hold turns the page, or does nothing.
#[gpui::test]
fn a_hold_that_loses_its_page_is_not_released(cx: &mut TestAppContext) {
    let hold = |name: &str, press: &[&str], release: &[&str]| {
        json!({ "gestures": [{
            "type": "hold", "identifier": name,
            "press_behavior": { "behaviors": press },
            "release_behavior": { "behaviors": release },
        }] })
    };
    for (press, page, reports, closes) in [
        (&["pager_next"][..], "two text", &["o-hold"][..], false),
        (&[], "in1 text", &["i-hold", "o-hold"], true),
    ] {
        let mut cx = cx.clone();
        let inner = hold("i-hold", &["pager_pause"], &["dismiss"]);
        let inner = tour(inner, pages(&["in1", "in2"]), vec![]);
        let scene = measured(around(hold("o-hold", press, &[]), inner));
        let mut scene = Scene::settled(&mut cx, scene);
        scene.take_events();
        let at = blank(&mut scene);
        scene.pull(at, &[(0., 0., 500)]);
        scene.wait(0.6);
        assert_eq!(in_view(&mut scene), [page]);
        scene.release(at);
        assert_eq!(reported(&mut scene), reports, "{press:?}");
        scene.wait(1.);
        assert_eq!(scene.is_dismissed(), closes, "{press:?}");
    }
}

/// The story around it turns the page after 2 s, which the inner one is held from 0.4 s on.
#[gpui::test]
fn a_story_goes_on_when_a_hold_loses_its_page(cx: &mut TestAppContext) {
    let gestures = json!({ "gestures": [{
        "type": "hold", "identifier": "i-hold",
        "press_behavior": { "behaviors": ["pager_pause"] }, "release_behavior": {},
    }] });
    let stories = vec![page("in1", lasts(1.5)), page("in2", json!({}))];
    let mut inner = tour(gestures, stories, vec![]);
    inner["identifier"] = json!("inner tour");
    let first = merged(json!({ "identifier": "inner", "view": inner }), lasts(2.));
    let outer = tour(json!({}), vec![first, page("two", json!({}))], vec![]);
    let mut scene = Scene::settled(cx, measured(outer));
    let at = blank(&mut scene);
    scene.pull(at, &[(0., 0., 500)]);
    scene.wait(2.2);
    assert_eq!(in_view(&mut scene), ["two text"]);
    scene.release(at);
    drag(&mut scene, RIGHT);
    scene.wait(1.);
    assert_eq!(in_view(&mut scene), ["in2 text"]);
}

#[gpui::test]
fn a_carousel_leaves_the_story_around_it_its_gestures(cx: &mut TestAppContext) {
    let gestures = json!([
        {
            "type": "hold", "identifier": "hold",
            "press_behavior": { "behaviors": ["pager_pause"] },
            "release_behavior": { "behaviors": ["pager_resume"] },
        },
        {
            "type": "swipe", "identifier": "down", "direction": "down",
            "behavior": { "behaviors": ["dismiss"] },
        },
        {
            "type": "tap", "identifier": "next", "location": "end",
            "behavior": { "behaviors": ["pager_next"] },
        },
    ]);
    let mut carousel = tour(json!({}), pages(&["in1", "in2"]), vec![]);
    carousel["identifier"] = json!("inner tour");
    let first = json!({ "identifier": "inner", "view": carousel });
    let pages = vec![merged(first, lasts(2.)), page("two", json!({}))];
    let story = measured(tour(json!({ "gestures": gestures }), pages, vec![]));
    let mut scene = Scene::settled(cx, story);

    let start = blank(&mut scene) + point(px(190.), px(-100.));
    let end = scene.pull(start, &[]);
    scene.wait(5.);
    assert_eq!(in_view(&mut scene), ["in1 text"]);
    scene.release(end);
    scene.click_at(start);
    scene.wait(0.6);
    assert_eq!(in_view(&mut scene), ["two text"]);
    let end = scene.pull(start, &[(0., 20., 50), (0., 300., 50)]);
    scene.release(end);
    scene.wait(0.6);
    assert!(scene.is_dismissed());
}

#[gpui::test]
fn a_drag_to_the_side_belongs_to_the_inner_pager_if_it_has_pages(cx: &mut TestAppContext) {
    for with in [false, true] {
        let mut cx = cx.clone();
        let look = |id| if with { gestures_of(id) } else { json!({}) };
        let view = tour(look("i"), pages(&["in1", "in2"]), vec![]);
        let mut scene = Scene::settled(&mut cx, measured(around(look("o"), view)));
        let place = scene.at("in1 text").left();
        assert_eq!(drag(&mut scene, RIGHT), ["in1 text"]);
        assert_eq!(drag(&mut scene, LEFT), ["in2 text"]);

        // Beyond its last page too, where it follows a third of the way.
        let start = blank(&mut scene);
        let end = scene.pull(start, &[(-20., 0., 60), (-200., 0., 60)]);
        assert_eq!(scene.at("in2 text").left() - place, px(-70.));
        assert_eq!(in_view(&mut scene), ["in2 text"]);
        scene.release(end);
        scene.wait(0.6);
        assert_eq!(in_view(&mut scene), ["in2 text"]);
        assert_eq!(drag(&mut scene, RIGHT), ["in1 text"]);
    }
}

#[gpui::test]
fn an_inner_pager_with_one_page_leaves_the_drag_to_the_outer_one(cx: &mut TestAppContext) {
    for (inner, outer) in [
        (json!({}), json!({})),
        (gestures_of("i"), gestures_of("o")),
        (
            merged(gestures_of("i"), json!({ "disable_swipe": true })),
            json!({}),
        ),
    ] {
        let mut cx = cx.clone();
        let view = tour(inner, pages(&["in1"]), vec![]);
        let mut scene = Scene::settled(&mut cx, measured(around(outer, view)));
        let place = scene.at("in1 text").left();
        let start = blank(&mut scene);
        let end = scene.pull(start, &[(-20., 0., 60), (-60., 0., 60)]);
        assert_eq!(scene.at("in1 text").left() - place, px(-60.));
        assert_eq!(in_view(&mut scene), ["in1 text", "two text"]);
        scene.release(end);
        scene.wait(0.6);
        assert_eq!(drag(&mut scene, LEFT), ["two text"]);
        assert_eq!(drag(&mut scene, RIGHT), ["in1 text"]);
    }
}

#[gpui::test]
fn an_inner_pager_drags_also_if_the_outer_one_must_not(cx: &mut TestAppContext) {
    let view = tour(json!({}), pages(&["in1", "in2"]), vec![]);
    let outer = json!({ "disable_swipe": true });
    let mut scene = Scene::settled(cx, measured(around(outer, view)));
    assert_eq!(drag(&mut scene, LEFT), ["in2 text"]);
}

/// The pages of such a pager stay a scroll area for the browser, which stands at its start.
#[gpui::test]
fn an_inner_pager_that_must_not_drag_keeps_the_way_to_the_next_page(cx: &mut TestAppContext) {
    let next = button("next", json!({ "button_click": ["pager_next"] }));
    let fixed = json!({ "disable_swipe": true });
    let view = tour(fixed, pages(&["in1", "in2", "in3"]), vec![next]);
    let layout = measured(between(view));
    // The button turns this many of its pages first.
    for (turns, on) in [(0, "in1 text"), (1, "in2 text"), (2, "in3 text")] {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, layout.clone());
        assert_eq!(drag(&mut scene, LEFT), ["in1 text"]);
        for _ in 0..turns {
            scene.click("next");
            scene.wait(0.6);
        }
        assert_eq!(drag(&mut scene, LEFT), [on]);
        assert_eq!(drag(&mut scene, RIGHT), ["zero text"], "from {on}");
    }
}

/// The mirror image of what was measured from left to right.
#[gpui::test]
fn from_right_to_left_it_keeps_the_other_way(cx: &mut TestAppContext) {
    let fixed = json!({ "disable_swipe": true });
    let layout = measured(between(tour(fixed, pages(&["in1", "in2"]), vec![])));
    let mut scene = Scene::with(cx, layout, Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    scene.wait(0.6);
    assert_eq!(drag(&mut scene, RIGHT), ["in1 text"]);
    assert_eq!(drag(&mut scene, RIGHT), ["in1 text"]);
    assert_eq!(drag(&mut scene, LEFT), ["zero text"]);
}

/// A row of six cells, longer than the page.
fn cells() -> Value {
    let cells = (1..=6).map(|it| sized(json!(200), json!(300), label(&format!("cell {it}"))));
    json!({
        "type": "scroll_layout", "direction": "horizontal",
        "view": list("horizontal", cells.collect()),
    })
}

#[gpui::test]
fn a_row_that_scrolls_keeps_the_way_on_which_it_still_can(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, measured(between(cells())));
    drag(&mut scene, LEFT);
    assert!(scene.has("cell 1"));
    drag(&mut scene, LEFT);
    assert!(!scene.has("two text"));
    assert_eq!(drag(&mut scene, RIGHT), ["zero text"]);
    drag(&mut scene, LEFT);
    let middle = blank(&mut scene);
    scene.wheel(middle, point(px(-2000.), px(0.)));
    assert_eq!(drag(&mut scene, LEFT), ["two text"]);
}

/// Every gesture of `pager`. The one that is called `gesture` does `behavior`, a hold when it ends.
fn gestures_with(pager: &str, gesture: &str, behavior: &str) -> Value {
    let mut pager = gestures_of(pager);
    for it in pager["gestures"].as_array_mut().unwrap() {
        if it["identifier"].as_str().unwrap().ends_with(gesture) {
            let key = match gesture {
                "hold" => "release_behavior",
                _ => "behavior",
            };
            it[key] = json!({ "behaviors": [behavior] });
        }
    }
    pager
}

/// What the pages report until the scene is gone, as in the Web SDK. A pager that closes the
/// scene does not keep the press from the others.
#[gpui::test]
fn every_gesture_of_a_press_is_reported_when_one_closes_the_scene(cx: &mut TestAppContext) {
    let nested = |inner, outer| {
        let pages = pages(&["in1", "in2"]);
        around(outer, tour(inner, pages, vec![]))
    };
    let closing = |pager, gesture| gestures_with(pager, gesture, "dismiss");
    let one = tour(closing("o", "hold"), pages(&["one", "two"]), vec![]);
    let turns = gestures_with("o", "tap", "pager_next");
    let end = ["resolution:", "pager_summary:", "pager_summary:"];
    let tap: &[_] = &[(0., 0., 100)];
    let hold: &[_] = &[(0., 0., 600)];
    for (view, way, expected, end) in [
        (
            nested(closing("i", "hold"), gestures_of("o")),
            hold,
            &["gesture:i-hold", "gesture:o-hold"][..],
            &end[..],
        ),
        (
            nested(closing("i", "tap"), turns),
            tap,
            &[
                "gesture:i-tap",
                "gesture:o-tap",
                "pager_completed:two",
                "page_view:two",
            ],
            &end,
        ),
        (
            nested(closing("i", "tap"), closing("o", "tap")),
            tap,
            &["gesture:i-tap", "gesture:o-tap"],
            &end,
        ),
        (
            nested(gestures_of("i"), closing("o", "tap")),
            tap,
            &["gesture:i-tap", "gesture:o-tap"],
            &end,
        ),
        (
            one,
            &[(0., 0., 600), (0., -300., 60)],
            &["gesture:o-hold", "gesture:o-up"],
            &end[..2],
        ),
    ] {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, measured(view));
        // Low enough for a swipe up that ends on the pager.
        let start = blank(&mut scene) + point(px(0.), px(180.));
        scene.take_events();
        let at = scene.pull(start, way);
        scene.release(at);
        scene.wait(1.);
        let names = scene.reports().into_iter().map(|report| {
            let id = [
                "gesture_identifier",
                "to_page_identifier",
                "page_identifier",
            ]
            .into_iter()
            .find_map(|key| report[1][key].as_str());
            let name = report[0].as_str().unwrap().trim_start_matches("in_app_");
            format!("{name}:{}", id.unwrap_or_default())
        });
        assert_eq!(names.collect::<Vec<_>>(), [expected, end].concat());
    }
}

/// Both taps set a value and close the scene. In the Web SDK the trigger that waits for the
/// values runs its actions once, after both gestures are reported.
#[gpui::test]
fn a_trigger_runs_once_when_two_gestures_close_the_scene(cx: &mut TestAppContext) {
    let set = |key: &str| {
        json!([
            { "type": "state_action", "action": { "type": "set", "key": key, "value": true } },
            { "type": "dismiss" },
        ])
    };
    let pager = |name: &str| {
        json!({ "gestures": [{
            "type": "tap", "identifier": format!("{name}-tap"), "location": "any",
            "outcomes": set(name),
        }] })
    };
    let equals = |key: &str| json!({ "scope": [key], "value": { "equals": true } });
    let mut view = around(pager("o"), tour(pager("i"), pages(&["in1", "in2"]), vec![]));
    view["state_triggers"] = json!([{
        "identifier": "both",
        "trigger_when_state_matches": { "and": [equals("i"), equals("o")] },
        "on_trigger": { "outcomes": [{ "type": "airship_action", "actions": { "fired": true } }] },
    }]);
    let view = json!({ "type": "state_controller", "view": view });
    let mut scene = Scene::settled(cx, measured(view));
    let at = blank(&mut scene);
    scene.take_events();
    scene.click_at(at);
    scene.wait(1.);
    let happened = scene
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            SceneViewEvent::Report { report, .. } if report.event_type() == "in_app_gesture" => {
                Some(report.body()["gesture_identifier"].as_str()?.to_owned())
            }
            SceneViewEvent::RunActions { .. } => Some("trigger".to_owned()),
            SceneViewEvent::Dismissed { .. } => Some("end".to_owned()),
            _ => None,
        });
    assert_eq!(
        happened.collect::<Vec<_>>(),
        ["i-tap", "o-tap", "trigger", "end"]
    );
}

/// The row starts at its right end there.
#[gpui::test]
fn from_right_to_left_a_row_that_scrolls_keeps_the_other_way(cx: &mut TestAppContext) {
    let layout = measured(between(cells()));
    let mut scene = Scene::with(cx, layout, Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    scene.wait(0.6);
    drag(&mut scene, RIGHT);
    let row = scene.at("pages");
    assert_eq!(scene.at("cell 1").right(), row.right());
    drag(&mut scene, RIGHT);
    assert!(!scene.has("two text"), "the row can still go to the right");
    assert_eq!(drag(&mut scene, LEFT), ["zero text"]);
    drag(&mut scene, RIGHT);
    let middle = blank(&mut scene);
    scene.wheel(middle, point(px(2000.), px(0.)));
    assert_eq!(drag(&mut scene, RIGHT), ["two text"]);
}

/// The Web SDK runs the holds from the inside out, also if one of them closes the scene.
#[gpui::test(iterations = 24)]
fn a_press_holds_every_pager_in_one_order(cx: &mut TestAppContext) {
    let names = ["in", "mid", "out"];
    let named = |name: &str, closes: bool| {
        let actions = json!([{ "add_custom_event_action": { "event_name": name } }]);
        let behaviors = if closes {
            json!(["dismiss"])
        } else {
            json!([])
        };
        json!({ "gestures": [{
            "type": "hold", "identifier": name, "release_behavior": {},
            "press_behavior": { "actions": actions, "behaviors": behaviors },
        }] })
    };
    for closing in [None, Some("in"), Some("out")] {
        let mut cx = cx.clone();
        let [inner, middle, outer] = names.map(|it| named(it, closing == Some(it)));
        let view = around(middle, tour(inner, pages(&["in1", "in2"]), vec![]));
        let mut scene = Scene::settled(&mut cx, measured(around(outer, view)));
        scene.take_events();
        let start = blank(&mut scene) + point(px(0.), px(100.));
        let end = scene.pull(start, &[(0., 0., 600)]);
        let ran: Vec<_> = scene
            .take_events()
            .into_iter()
            .filter_map(|it| match it {
                SceneViewEvent::RunActions { actions, .. } => {
                    let name = &actions["add_custom_event_action"]["event_name"];
                    Some(name.as_str().unwrap().to_owned())
                }
                _ => None,
            })
            .collect();
        scene.release(end);
        assert_eq!(ran, names, "{closing:?} closes");
    }
}
