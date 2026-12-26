//! Clicks on pages that are still on their way because another one came up. What each comes to
//! was measured in the Web SDK.

use gpui::{Modifiers, MouseButton, TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full, layout};

const LINK: &str = "[terms](https://example.com/terms)";

/// `view` with a tap that shows the words `ran`.
fn runs(view: Value, ran: &str) -> Value {
    let action = json!({ "type": "set", "key": ran, "value": true });
    let handlers = json!([{ "type": "tap", "state_actions": [action] }]);
    merged(view, json!({ "event_handlers": handlers }))
}

fn turner(identifier: &str, behavior: &str) -> Value {
    button(identifier, json!({ "button_click": [behavior] }))
}

fn page_with(identifier: &str, views: Vec<Value>) -> Value {
    page(identifier, json!({ "view": column(views) }))
}

/// `view`, with words for each of `effects` that ran.
fn telling(view: Value, effects: &[&str]) -> Value {
    let mut items = vec![sized(json!("100%"), json!("100%"), view)];
    for ran in effects {
        let words = visible_when(label(ran), ran, json!(true));
        items.push(sized(json!("100%"), json!(20), words));
    }
    with_state(list("vertical", items))
}

/// Three pages with `views` on the second, and buttons for both ways below them.
fn pages_with(views: Vec<Value>) -> Value {
    let pages = vec![
        page("one", json!({})),
        page_with("two", views),
        page("three", json!({})),
    ];
    let below = vec![
        turner("next", "pager_next"),
        turner("back", "pager_previous"),
    ];
    tour(json!({}), pages, below)
}

fn target() -> Value {
    runs(button("target", json!({})), "ran")
}

fn open<'a>(cx: &'a mut TestAppContext, view: Value) -> Scene<'a> {
    Scene::settled(cx, full(telling(view, &["ran", "outer ran"])))
}

#[gpui::test]
fn nothing_on_the_pages_takes_a_click_until_they_are_there(cx: &mut TestAppContext) {
    let icon = json!({ "type": "icon", "icon": "close", "color": hex("#000000"), "scale": 0.5 });
    let own = |kind: &str, extra: Value| {
        runs(
            merged(json!({ "type": kind, "identifier": "it" }), extra),
            "ran",
        )
    };
    let words = || json!({ "view": label("Inside") });
    let of = |kind: &str, view: Value| json!({ "type": kind, "identifier": "all", "view": view });
    let answer = json!({ "reporting_value": "a", "style": box_style() });
    let stack = merged(
        column(vec![label("Inside")]),
        json!({ "identifier": "it", "background_color": hex("#EEEEEE") }),
    );
    for (view, at) in [
        (runs(button("it", json!({})), "ran"), "it"),
        (own("button_layout", words()), "it"),
        (own("image_button", json!({ "image": icon })), "it"),
        (own("toggle", json!({ "style": box_style() })), "it"),
        (own("basic_toggle_layout", words()), "it"),
        (
            of("checkbox_controller", own("checkbox", answer.clone())),
            "it",
        ),
        (
            of("radio_input_controller", own("radio_input", answer)),
            "it",
        ),
        (runs(label("Words"), "ran"), "Words"),
        (runs(stack, "ran"), "Inside"),
    ] {
        let mut scene = open(cx, pages_with(vec![view.clone()]));
        scene.click("next");
        scene.wait(0.25);
        scene.click(at);
        scene.wait(0.4);
        assert!(!scene.has("ran"), "during the turn: {view}");
        scene.click(at);
        assert!(scene.has("ran"), "after it: {view}");
    }
}

#[gpui::test]
fn a_number_of_a_score_waits_too(cx: &mut TestAppContext) {
    let numbers = json!({
        "type": "number_range", "start": 0, "end": 2, "spacing": 60,
        "bindings": bindings(),
    });
    let score = json!({ "type": "score", "identifier": "it", "style": numbers });
    let mut scene = open(cx, pages_with(vec![score]));
    let color = |scene: &mut Scene<'_>| scene.background_of("score-1").unwrap().as_solid();
    scene.click("next");
    scene.wait(0.25);
    let before = color(&mut scene);
    scene.click("score-1");
    scene.wait(0.4);
    assert_eq!(color(&mut scene), before);
    scene.click("score-1");
    assert_ne!(color(&mut scene), before);
}

/// The click that is lost does not count for the 100 ms that a button waits between two.
#[gpui::test]
fn pages_take_clicks_from_the_end_of_their_way_on(cx: &mut TestAppContext) {
    let mut scene = open(cx, pages_with(vec![target()]));
    scene.click("next");
    scene.wait(0.49);
    scene.click("target");
    assert!(!scene.has("ran"));
    scene.wait(0.01);
    scene.click("target");
    assert!(scene.has("ran"));
}

#[gpui::test]
fn every_turn_begins_the_wait_anew(cx: &mut TestAppContext) {
    for (behavior, at) in [("pager_next", "on three"), ("pager_previous", "on one")] {
        let pages = ["one", "two", "three"].map(|name| {
            let target = button(&format!("on {name}"), json!({}));
            page_with(name, vec![runs(target, "ran")])
        });
        let below = vec![turner("next", "pager_next"), turner("then", behavior)];
        let mut scene = open(cx, tour(json!({}), pages.to_vec(), below));
        scene.click("next");
        scene.wait(0.3);
        scene.click("then");
        scene.wait(0.4);
        scene.click(at);
        assert!(!scene.has("ran"), "{behavior}");
        scene.wait(0.1);
        scene.click(at);
        assert!(scene.has("ran"), "{behavior}");
    }
}

#[gpui::test]
fn a_page_that_comes_by_the_clock_waits_too(cx: &mut TestAppContext) {
    let first = page("one", lasts(2.));
    let pages = vec![first, page_with("two", vec![target()])];
    let mut scene = open(cx, tour(json!({}), pages, vec![]));
    while !scene.has("target") {
        scene.wait(0.05);
    }
    scene.wait(0.2);
    scene.click("target");
    assert!(!scene.has("ran"));
    scene.wait(0.5);
    scene.click("target");
    assert!(scene.has("ran"));
}

/// Two quick clicks on one spot turn one page.
#[gpui::test]
fn the_button_of_the_next_page_waits(cx: &mut TestAppContext) {
    let pages = ["one", "two", "three"].map(|name| {
        page_with(
            name,
            vec![turner(&format!("from {name}"), "pager_next"), label(name)],
        )
    });
    let mut scene = open(cx, tour(json!({}), pages.to_vec(), vec![]));
    let spot = scene.at("from one").center();
    scene.click_at(spot);
    scene.wait(0.25);
    scene.click_at(spot);
    scene.wait(0.6);
    assert!(scene.has("from two"));
    scene.click_at(spot);
    scene.wait(0.6);
    assert!(scene.has("from three"));
}

#[gpui::test]
fn a_turn_by_a_drag_keeps_clicks_away_and_one_that_springs_back_does_not(cx: &mut TestAppContext) {
    let pages = vec![
        page_with("one", vec![runs(button("first", json!({})), "ran")]),
        page_with("two", vec![target()]),
    ];
    let view = tour(json!({}), pages, vec![]);

    let mut scene = open(cx, view.clone());
    let pages = scene.at("pages");
    scene.drag(pages.center(), point(pages.size.width * -0.4, px(0.)));
    scene.wait(0.3);
    scene.click("target");
    assert!(!scene.has("ran"));
    scene.wait(0.3);
    scene.click("target");
    assert!(scene.has("ran"));

    let mut scene = open(cx, view);
    let from = scene.at("pages").center();
    let end = scene.pull(from, &[(-40., 0., 100), (0., 0., 100), (0., 0., 100)]);
    scene.release(end);
    scene.wait(0.05);
    scene.click("first");
    assert!(scene.has("ran"));
}

/// In the Web SDK such pages lose clicks until the next turn is over.
#[gpui::test]
fn a_turn_that_a_drag_catches_ends_as_every_other(cx: &mut TestAppContext) {
    let mut scene = open(cx, pages_with(vec![target()]));
    scene.click("next");
    scene.wait(0.25);
    let from = scene.at("pages").center();
    let end = scene.pull(from, &[(-20., 0., 40), (-20., 0., 40), (-20., 0., 40)]);
    scene.release(end);
    scene.wait(0.05);
    scene.click("target");
    assert!(!scene.has("ran"));
    scene.wait(0.1);
    scene.click("target");
    assert!(scene.has("ran"));
}

/// Neither a control on the page, nor its words, nor a bare spot.
#[gpui::test]
fn a_click_on_moving_pages_does_not_reach_what_they_are_in(cx: &mut TestAppContext) {
    let views = || vec![button("still", json!({})), label("words")];
    let around = |view: Value| {
        let outer = list("vertical", vec![sized(json!("100%"), json!("100%"), view)]);
        runs(merged(outer, json!({ "identifier": "outer" })), "outer ran")
    };
    for spot in ["words", "bare", "footer"] {
        let pages = vec![page("one", json!({})), page_with("two", views())];
        let below = vec![turner("next", "pager_next"), label("footer")];
        let mut scene = open(cx, around(tour(json!({}), pages, below)));
        scene.click("next");
        scene.wait(0.25);
        let at = match spot {
            "bare" => scene.at("pages").bottom_right() - point(px(100.), px(20.)),
            _ => scene.at(spot).center(),
        };
        scene.click_at(at);
        assert_eq!(scene.has("outer ran"), spot == "footer", "{spot}");
        scene.wait(0.4);
        scene.click_at(at);
        assert!(scene.has("outer ran"), "{spot}, later");
    }
}

#[gpui::test]
fn only_the_pages_that_move_lose_clicks(cx: &mut TestAppContext) {
    let beside = || runs(button("beside", json!({})), "outer ran");
    let inner = || {
        let pages = vec![page("in1", json!({})), page_with("in2", vec![target()])];
        let below = vec![turner("inner next", "pager_next"), beside()];
        let inner = tour(json!({}), pages, below);
        merged(inner, json!({ "identifier": "inner tour" }))
    };
    let half = |view: Value| sized(json!("100%"), json!("50%"), view);

    let other = || runs(button("other page", json!({})), "outer ran");
    // The pager that turns is on a page of the other one, and then beside it.
    let both = list("vertical", vec![half(inner()), half(column(vec![other()]))]);
    let holds = page("holds", json!({ "view": both }));
    let nested = tour(json!({}), vec![holds, page("last", json!({}))], vec![]);
    let alone = tour(json!({}), vec![page_with("other", vec![other()])], vec![]);
    let both = list("vertical", vec![half(inner()), half(alone)]);
    for (view, what) in [(nested, "nested"), (both, "beside")] {
        for taken in ["beside", "other page"] {
            let mut scene = open(cx, view.clone());
            scene.click("inner next");
            scene.wait(0.25);
            scene.click("target");
            assert!(!scene.has("ran"), "{what}");
            scene.click(taken);
            assert!(scene.has("outer ran"), "{what}: {taken}");
            scene.wait(0.3);
            scene.click("target");
            assert!(scene.has("ran"), "{what}");
        }
    }
}

#[gpui::test]
fn pages_that_move_keep_clicks_from_a_pager_on_them(cx: &mut TestAppContext) {
    let inner = tour(json!({}), vec![page_with("in1", vec![target()])], vec![]);
    let inner = merged(inner, json!({ "identifier": "inner tour" }));
    let pages = vec![
        page("one", json!({})),
        page("two", json!({ "view": inner })),
    ];
    let next = turner("next", "pager_next");
    let mut scene = open(cx, tour(json!({}), pages, vec![next]));
    scene.click("next");
    scene.wait(0.25);
    scene.click("target");
    assert!(!scene.has("ran"));
    scene.wait(0.3);
    scene.click("target");
    assert!(scene.has("ran"));
}

/// Neither by the mouse nor by enter, which a browser makes a click on the link.
#[gpui::test]
fn a_link_on_moving_pages_does_not_open(cx: &mut TestAppContext) {
    for by_key in [false, true] {
        let mut scene = open(cx, pages_with(vec![label(LINK)]));
        scene.click("next");
        scene.wait(0.2);
        let open = |scene: &mut Scene<'_>| {
            if by_key {
                scene.press("enter");
            } else {
                let at = scene.at(LINK).origin + point(px(10.), px(8.));
                scene.click_at(at);
            }
        };
        if by_key {
            scene.press("tab");
        }
        open(&mut scene);
        assert_eq!(scene.urls(), [] as [&str; 0], "by key: {by_key}");
        scene.wait(0.4);
        open(&mut scene);
        assert_eq!(
            scene.urls(),
            ["https://example.com/terms"],
            "by key: {by_key}"
        );
    }
}

#[gpui::test]
fn keys_press_what_is_on_moving_pages(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let mut scene = open(cx, pages_with(vec![target()]));
        scene.click("next");
        scene.wait(0.1);
        scene.press("tab");
        assert_eq!(scene.focused(), "target label");
        scene.press(key);
        assert!(scene.has("ran"), "{key}");
    }
}

#[gpui::test]
fn a_press_counts_when_it_ends(cx: &mut TestAppContext) {
    let mut scene = open(cx, pages_with(vec![target()]));
    scene.click("next");
    scene.wait(0.45);
    let at = scene.at("target").center();
    scene
        .cx
        .simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    scene.wait(0.1);
    scene.release(at);
    assert!(scene.has("ran"));
}

/// The press gives a field the focus, and the tap of a pager is a gesture.
#[gpui::test]
fn a_field_and_a_tap_of_the_pager_do_not_wait(cx: &mut TestAppContext) {
    let field = text_input("name", "text", json!({}));
    let mut scene = open(cx, pages_with(vec![field]));
    scene.click("next");
    scene.wait(0.2);
    scene.click("name");
    assert_eq!(scene.focused_role(), "TextInput");

    let turn = json!({ "gestures": [{
        "type": "tap", "identifier": "on", "location": "any",
        "behavior": { "behaviors": ["pager_next"] },
    }] });
    let pages = ["one", "two", "three"].map(|name| page(name, json!({})));
    let mut scene = open(cx, tour(turn, pages.to_vec(), vec![]));
    let at = scene.at("pages").center();
    scene.click_at(at);
    scene.wait(0.2);
    scene.click_at(at);
    scene.wait(0.6);
    assert!(scene.has("three text"));
}

#[gpui::test]
fn without_motion_pages_take_clicks_at_once(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut scene = open(cx, pages_with(vec![target()]));
    scene.click("next");
    scene.click("target");
    assert!(scene.has("ran"));
}

/// The page `name` with a button that shows the words `ran`.
fn target_page(name: &str) -> Value {
    let target = button(&format!("on {name}"), json!({}));
    page_with(name, vec![runs(target, "ran")])
}

/// `view` in the presentations that turn their pages without a way.
fn at_once(view: Value) -> [(&'static str, Value); 2] {
    let view = telling(view, &["ran", "outer ran"]);
    [
        ("banner", banner("top", json!({}), view.clone())),
        (
            "embedded",
            embedded(json!({ "width": "100%", "height": "100%" }), view),
        ),
    ]
}

#[gpui::test]
fn pages_outside_of_a_modal_are_there_at_once(cx: &mut TestAppContext) {
    let pages = || ["one", "two"].map(target_page).to_vec();
    let clock = merged(target_page("one"), lasts(1.));
    let turn = || vec![turner("turn", "pager_next_or_first")];
    let back = vec![turner("back", "pager_previous")];
    let tap = json!({ "gestures": [{
        "type": "tap", "identifier": "it", "location": "any",
        "behavior": { "behaviors": ["pager_next"] },
    }] });
    type Turn = fn(&mut Scene<'_>);
    let press: Turn = |scene| scene.click("turn");
    let twice: Turn = |scene| {
        scene.click("turn");
        scene.wait(0.6);
        scene.click("turn");
    };
    let touch: Turn = |scene| {
        let area = scene.at("pages");
        scene.click_at(area.bottom_left() + point(px(5.), px(-5.)));
    };
    let drag: Turn = |scene| {
        let area = scene.at("pages");
        scene.drag(area.center(), point(area.size.width * -0.4, px(0.)));
    };
    for (name, view, turn, target) in [
        ("button", tour(json!({}), pages(), turn()), press, "on two"),
        (
            "clock",
            tour(json!({}), vec![clock, target_page("two")], vec![]),
            |scene| scene.wait(0.5),
            "on two",
        ),
        ("gesture", tour(tap, pages(), vec![]), touch, "on two"),
        (
            "around the end",
            tour(json!({}), pages(), turn()),
            twice,
            "on one",
        ),
        ("drag", tour(json!({}), pages(), vec![]), drag, "on two"),
        (
            "back",
            tour(json!({}), pages(), [turn(), back].concat()),
            |scene| {
                scene.click("turn");
                scene.wait(0.6);
                scene.click("back");
            },
            "on one",
        ),
    ] {
        for (kind, scene) in at_once(view) {
            let mut scene = Scene::settled(cx, layout(&scene));
            turn(&mut scene);
            let left = scene.at("pages").left();
            let page = scene.at(target).left();
            assert!(page >= left, "{name} in a {kind}: {page} of {left}");
            scene.click(target);
            assert!(scene.has("ran"), "{name} in a {kind}");
        }
    }
}

/// They still follow the pointer until it lets go.
#[gpui::test]
fn pages_outside_of_a_modal_spring_back_at_once(cx: &mut TestAppContext) {
    let pages = ["one", "two"].map(target_page).to_vec();
    for (kind, scene) in at_once(tour(json!({}), pages, vec![])) {
        let mut scene = Scene::settled(cx, layout(&scene));
        let rest = scene.at("on one").left();
        let from = scene.at("pages").center();
        let end = scene.pull(from, &[(-40., 0., 100), (-40., 0., 100), (-40., 0., 100)]);
        assert_eq!(scene.at("on one").left(), rest - px(40.), "{kind}");
        scene.release(end);
        assert_eq!(scene.at("on one").left(), rest, "{kind}");
        scene.click("on one");
        assert!(scene.has("ran"), "{kind}");
    }
}
