//! What a press does on a control that is inside something that can be tapped.

use airship_layout::model::AirshipLayout;
use gpui::{
    KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, TestAppContext, point, px,
};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full};

/// What a tap on the view with this name sets.
fn tapped(name: &str) -> Value {
    let action = json!({ "type": "set", "key": name, "value": "yes" });
    json!({ "event_handlers": [{ "type": "tap", "state_actions": [action] }] })
}

fn view(kind: &str, identifier: &str, extra: Value) -> Value {
    let view = json!({ "type": kind, "identifier": identifier });
    merged(view, extra)
}

fn controller(kind: &str, view: Value) -> Value {
    json!({ "type": kind, "identifier": format!("{kind} of it"), "view": view })
}

/// `inner` below some words, in an outer view that can be tapped.
fn nested(outer: &str, inner: Value) -> Value {
    let needed = text_input("needed", "text", json!({ "required": true }));
    nested_above(outer, inner, needed)
}

fn nested_above(outer: &str, inner: Value, below: Value) -> Value {
    let around = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(40), label("Around")),
            sized(json!("100%"), json!(80), inner),
        ],
    );
    let handler = tapped("outer");
    let outer = match outer {
        "linear_layout" => merged(around, merged(handler, json!({ "identifier": "outer" }))),
        "label_button" => view(outer, "outer", merged(handler, json!({ "label": around }))),
        _ => view(outer, "outer", merged(handler, json!({ "view": around }))),
    };
    let outer = match outer["type"].as_str().unwrap() {
        "checkbox_toggle_layout" => controller(
            "checkbox_controller",
            merged(outer, json!({ "reporting_value": "outer" })),
        ),
        "radio_input_toggle_layout" => controller(
            "radio_input_controller",
            merged(outer, json!({ "reporting_value": "outer" })),
        ),
        "score_toggle_layout" => controller(
            "score_controller",
            merged(outer, json!({ "reporting_value": 1 })),
        ),
        _ => outer,
    };
    let ran = |name: &str| visible_when(label(&format!("{name} ran")), name, json!("yes"));
    with_state(form(vec![ran("outer"), ran("inner"), outer, below]))
}

const OUTER: [&str; 7] = [
    "label_button",
    "button_layout",
    "linear_layout",
    "basic_toggle_layout",
    "checkbox_toggle_layout",
    "radio_input_toggle_layout",
    "score_toggle_layout",
];

/// What presses a control in Edge.
const PRESSES: [&str; 10] = [
    "enter",
    "shift-enter",
    "ctrl-enter",
    "alt-enter",
    "ctrl-shift-enter",
    "space",
    "shift-space",
    "ctrl-space",
    "alt-space",
    "ctrl-shift-space",
];

fn inner_button(extra: Value) -> Value {
    button("inner", merged(tapped("inner"), extra))
}

/// Which of the outer and the inner view did something.
fn ran(scene: &mut Scene<'_>) -> (bool, bool) {
    (scene.has("outer ran"), scene.has("inner ran"))
}

fn has_focus(scene: &mut Scene<'_>, name: &str) {
    for _ in 0..6 {
        if scene.focused() == name {
            return;
        }
        scene.press("tab");
    }
    panic!("{name} never has the focus");
}

#[gpui::test]
fn a_control_keeps_the_press_from_what_it_is_in(cx: &mut TestAppContext) {
    let inner = |kind: &str, extra: Value| view(kind, "inner", merged(tapped("inner"), extra));
    let icon = json!({ "type": "icon", "icon": "close", "color": hex("#000000"), "scale": 0.5 });
    let words = || json!({ "view": label("Inner") });
    let answer = |extra: Value| merged(json!({ "reporting_value": "a" }), extra);
    let look = || json!({ "style": box_style() });
    let controls = [
        inner_button(json!({})),
        inner("image_button", json!({ "image": icon })),
        inner("button_layout", words()),
        inner("toggle", look()),
        inner("basic_toggle_layout", words()),
        controller("checkbox_controller", inner("checkbox", answer(look()))),
        controller(
            "radio_input_controller",
            inner("radio_input", answer(look())),
        ),
        controller(
            "checkbox_controller",
            inner("checkbox_toggle_layout", answer(words())),
        ),
        controller(
            "radio_input_controller",
            inner("radio_input_toggle_layout", answer(words())),
        ),
    ];
    for control in controls {
        for outer in OUTER {
            let mut scene = Scene::settled(cx, full(nested(outer, control.clone())));
            scene.click("inner");
            assert_eq!(ran(&mut scene), (false, true), "{control} in {outer}");
            scene.click("Around");
            assert_eq!(ran(&mut scene), (true, true), "beside {control} in {outer}");
        }
    }
}

#[gpui::test]
fn a_view_that_is_no_control_shares_the_press_with_what_it_is_in(cx: &mut TestAppContext) {
    let stack = list(
        "vertical",
        vec![sized(json!("100%"), json!(80), label("Inner"))],
    );
    for inner in [stack, label("Inner")] {
        for outer in OUTER {
            let inner = merged(inner.clone(), tapped("inner"));
            let mut scene = Scene::settled(cx, full(nested(outer, inner)));
            scene.click("Inner");
            assert_eq!(ran(&mut scene), (true, true), "{outer}");
        }
    }
}

#[gpui::test]
fn the_label_of_a_button_has_a_tap_of_its_own(cx: &mut TestAppContext) {
    let words = merged(label("Own"), tapped("inner"));
    let outer = view(
        "label_button",
        "outer",
        merged(tapped("outer"), json!({ "label": words })),
    );
    let said = |name: &str| visible_when(label(&format!("{name} ran")), name, json!("yes"));
    let layout = || {
        full(with_state(list(
            "vertical",
            vec![
                sized(json!("100%"), json!(20), said("outer")),
                sized(json!("100%"), json!(20), said("inner")),
                sized(json!(200), json!("auto"), outer.clone()),
            ],
        )))
    };
    let mut scene = Scene::settled(cx, layout());
    let area = scene.at("outer");
    scene.click_at(area.center());
    assert_eq!(ran(&mut scene), (true, true));

    let mut scene = Scene::settled(cx, layout());
    scene.press("tab enter");
    assert_eq!(ran(&mut scene), (true, false));
}

/// A button with round corners that is covered on its left half. Its label has a tap too.
fn half_covered(cover: Value) -> Value {
    let words = merged(label("Own"), tapped("inner"));
    let round = json!({ "label": words, "border": { "radius": 40 } });
    let below = view("label_button", "inner", round);
    let place = |view: Value, width: Value| {
        let place = json!({ "position": { "horizontal": "start", "vertical": "center" } });
        merged(sized(width, json!("100%"), view), place)
    };
    let items = [place(below, json!("100%")), place(cover, json!("50%"))];
    json!({ "type": "container", "items": items })
}

#[gpui::test]
fn the_tap_of_a_label_is_only_where_its_button_is_pressed(cx: &mut TestAppContext) {
    let yellow = json!({ "background_color": hex("#ffee00") });
    let covers = [
        merged(label("Cover"), yellow.clone()),
        button("cover", yellow),
    ];
    for cover in covers {
        let layout = nested("linear_layout", half_covered(cover.clone()));
        let mut scene = Scene::settled(cx, full(layout));
        let area = scene.at("inner");
        let covered = area.center() - point(area.size.width / 4., px(0.));
        let free = area.center() + point(area.size.width / 4., px(0.));
        scene.click_at(covered);
        assert!(!ran(&mut scene).1, "under {cover}");
        scene.drag(covered, free - covered);
        assert!(!ran(&mut scene).1, "from {cover}");
        scene.click_at(area.top_right() + point(px(-4.), px(4.)));
        assert!(!ran(&mut scene).1, "in a cut off corner");
        // The outer view ran, whose words moved the button down.
        let free = scene.at("inner").center() + point(area.size.width / 4., px(0.));
        scene.click_at(free);
        assert!(ran(&mut scene).1, "beside {cover}");
    }
}

#[gpui::test]
fn a_button_that_is_off_leaves_the_press_to_what_it_is_in(cx: &mut TestAppContext) {
    for outer in OUTER {
        let off = inner_button(json!({ "enabled": ["form_validation"] }));
        let mut scene = Scene::settled(cx, full(nested(outer, off)));
        scene.click("inner");
        assert_eq!(ran(&mut scene), (true, false), "{outer}");
    }
}

/// The inputs of a form are off once it is submitted.
#[gpui::test]
fn an_input_that_is_off_keeps_the_press_unless_it_is_a_toggle_layout(cx: &mut TestAppContext) {
    let look = || json!({ "style": box_style() });
    let answer = |extra: Value| merged(json!({ "reporting_value": "a" }), extra);
    let words = || json!({ "view": label("Inner") });
    let inner = |kind: &str, extra: Value| view(kind, "inner", extra);
    let checks = |view: Value| controller("checkbox_controller", view);
    let radios = |view: Value| controller("radio_input_controller", view);
    let numbers = json!({ "type": "number_range", "start": 1, "end": 3, "bindings": bindings() });
    let list = json!({
        "options": { "type": "static", "options": [{ "reporting_value": "a", "label": "One" }] },
        "text_appearance": {},
    });
    let inputs = [
        (inner("toggle", look()), "inner", true),
        (checks(inner("checkbox", answer(look()))), "inner", true),
        (radios(inner("radio_input", answer(look()))), "inner", true),
        (inner("score", json!({ "style": numbers })), "score-2", true),
        (text_input("inner", "text", json!({})), "inner", true),
        (inner("dropdown_input", list), "inner", true),
        (inner("basic_toggle_layout", words()), "inner", false),
        (
            checks(inner("checkbox_toggle_layout", answer(words()))),
            "inner",
            false,
        ),
        (
            radios(inner("radio_input_toggle_layout", answer(words()))),
            "inner",
            false,
        ),
    ];
    for (input, area, keeps) in inputs {
        // The other outer views are inputs, and off as well.
        for outer in ["label_button", "button_layout", "linear_layout"] {
            let layout = nested_above(outer, input.clone(), submit());
            let mut scene = Scene::settled(cx, full(layout));
            scene.hand_in();
            scene.click(area);
            assert_eq!(ran(&mut scene), (!keeps, false), "{input} in {outer}");
            scene.click("Around");
            assert_eq!(ran(&mut scene), (true, false), "beside {input} in {outer}");
        }
    }
}

/// A video is no page of the web, and leaves the click to what it is in as well.
#[gpui::test]
fn a_page_of_the_web_keeps_the_press(cx: &mut TestAppContext) {
    let url = "https://example.com/page";
    let media = |kind: &str| json!({ "type": "media", "media_type": kind, "media_fit": "center_inside", "url": url });
    let hosted = [
        (json!({ "type": "web_view", "url": url }), true),
        (media("youtube"), true),
        (media("video"), false),
    ];
    for (view, keeps) in hosted {
        for outer in OUTER {
            let mut scene = Scene::settled(cx, full(nested(outer, view.clone())));
            let beside = scene.at("way_out").origin - point(px(20.), px(0.));
            scene.click_at(beside);
            assert_eq!(ran(&mut scene), (!keeps, false), "{view} in {outer}");
        }
        for outer in OUTER {
            let mut scene = Scene::settled(cx, full(nested(outer, view.clone())));
            scene.click("way_out");
            assert_eq!(ran(&mut scene), (!keeps, false), "{view} in {outer}");
            assert_eq!(scene.urls(), [url], "{view} in {outer}");
            scene.click("Around");
            assert_eq!(ran(&mut scene), (true, false), "beside {view} in {outer}");
        }
    }
}

/// The other button ends the click of the left one.
#[gpui::test]
fn another_mouse_button_does_not_click(cx: &mut TestAppContext) {
    for other in [MouseButton::Right, MouseButton::Middle] {
        let layout = nested("label_button", inner_button(json!({})));
        let mut scene = Scene::settled(cx, full(layout));
        let none = Modifiers::none();
        let at = scene.at("inner").center();
        scene.cx.simulate_mouse_down(at, MouseButton::Left, none);
        scene.cx.simulate_mouse_down(at, other, none);
        scene.cx.simulate_mouse_up(at, other, none);
        assert_eq!(ran(&mut scene), (false, false), "{other:?}");
        scene.release(at);
        assert_eq!(ran(&mut scene), (false, false), "{other:?}");
        scene.click("inner");
        assert_eq!(ran(&mut scene), (false, true), "{other:?}");
    }
}

/// Without a tap of its own a field does nothing with the click, and still keeps it.
#[gpui::test]
fn a_field_keeps_the_press_too(cx: &mut TestAppContext) {
    for extra in [json!({}), tapped("inner")] {
        let has_tap = extra != json!({});
        for outer in OUTER {
            let field = text_input("inner", "text", extra.clone());
            let mut scene = Scene::settled(cx, full(nested(outer, field)));
            scene.click("inner");
            assert_eq!(ran(&mut scene), (false, has_tap), "{outer}");
            let from = scene.at("inner").center();
            let to = scene.at("Around").center();
            scene.drag(from, to - from);
            assert_eq!(
                ran(&mut scene),
                (true, has_tap),
                "out of the field in {outer}"
            );
        }
    }
}

/// A number keeps the click. What is beside the numbers does so only for a tap of the score.
#[gpui::test]
fn a_score_keeps_the_press_on_its_numbers(cx: &mut TestAppContext) {
    let numbers = json!({
        "type": "number_range", "start": 1, "end": 3, "spacing": 20, "bindings": bindings(),
    });
    for extra in [json!({}), tapped("inner")] {
        let has_tap = extra != json!({});
        for outer in OUTER {
            let score = merged(json!({ "style": numbers }), extra.clone());
            let score = view("score", "inner", score);
            let mut scene = Scene::settled(cx, full(nested(outer, score)));
            let number = scene.at("score-2");
            scene.click_at(number.center());
            assert_eq!(ran(&mut scene), (false, false), "a number in {outer}");
            scene.click_at(number.top_right() + point(px(4.), px(8.)));
            assert_eq!(ran(&mut scene), (!has_tap, has_tap), "a gap in {outer}");
        }
    }
}

/// In Edge a click is on what both ends of the press are in. Two numbers are two views there.
#[gpui::test]
fn a_press_from_number_to_number_is_a_click_on_what_the_score_is_in(cx: &mut TestAppContext) {
    let numbers = json!({
        "type": "number_range", "start": 1, "end": 3, "spacing": 20, "bindings": bindings(),
    });
    let score = || view("score", "inner", json!({ "style": numbers }));
    let ends = [
        ("score-1", "score-2", true),
        ("score-3", "score-1", true),
        ("score-2", "score-2", false),
        ("score-2", "Around", true),
        ("Around", "score-2", true),
    ];
    for outer in ["label_button", "button_layout", "linear_layout"] {
        for (from, to, runs) in ends {
            for is_sent in [false, true] {
                let layout = nested_above(outer, score(), submit());
                let mut scene = Scene::settled(cx, full(layout));
                if is_sent {
                    scene.hand_in();
                }
                let start = scene.at(from).center();
                let end = scene.at(to).center();
                scene.drag(start, end - start);
                let what = format!("{from} to {to} in {outer}, sent: {is_sent}");
                assert_eq!(ran(&mut scene), (runs, false), "{what}");
            }
        }
    }
}

#[gpui::test]
fn what_takes_no_tap_leaves_the_press_to_what_it_is_in(cx: &mut TestAppContext) {
    let in_pager = |below: Value| {
        let pages = vec![page("one", json!({})), page("two", json!({}))];
        let pages = json!({ "type": "pager", "identifier": "pages", "items": pages });
        let parts = vec![
            sized(json!("100%"), json!(40), pages),
            sized(json!("100%"), json!(40), below),
        ];
        let view = list("vertical", parts);
        json!({ "type": "pager_controller", "identifier": "tour", "view": view })
    };
    let dots = json!({ "type": "pager_indicator", "spacing": 4, "bindings": bindings() });
    let bars = json!({
        "type": "story_indicator", "source": { "type": "pager" },
        "style": {
            "type": "linear_progress", "direction": "horizontal", "sizing": "equal", "spacing": 4,
            "progress_color": hex("#003366"), "track_color": hex("#dddddd"),
        },
    });
    let list = json!({
        "type": "dropdown_input", "identifier": "inner",
        "text_appearance": { "font_size": 14, "color": hex("#000000") },
        "options": { "type": "static", "options": [{ "reporting_value": "a", "label": "One" }] },
    });
    for (inner, below) in [(in_pager(dots), 60.), (in_pager(bars), 60.), (list, 40.)] {
        for outer in OUTER {
            let mut scene = Scene::settled(cx, full(nested(outer, inner.clone())));
            let around = scene.at("Around");
            scene.click_at(around.center() + point(px(0.), px(below)));
            assert_eq!(ran(&mut scene), (true, false), "{inner} in {outer}");
        }
    }
}

#[gpui::test]
fn a_key_is_for_the_one_that_has_the_focus(cx: &mut TestAppContext) {
    let layout = || nested("button_layout", inner_button(json!({})));
    for key in PRESSES {
        let mut scene = Scene::settled(cx, full(layout()));
        has_focus(&mut scene, "inner label");
        scene.press(key);
        assert_eq!(ran(&mut scene), (false, true), "{key}");
    }
}

/// A button that is off can have the focus all the same, and leaves a key as it leaves a click.
#[gpui::test]
fn a_key_on_a_button_that_is_off_is_for_what_it_is_in(cx: &mut TestAppContext) {
    let off = json!({ "enabled": ["form_validation"] });
    let words = json!({ "view": label("Inner"), "content_description": "inner label" });
    let words = merged(words, tapped("inner"));
    let inners = [
        inner_button(off.clone()),
        view("button_layout", "inner", merged(words, off.clone())),
    ];
    for inner in inners {
        for outer in OUTER {
            for key in PRESSES {
                let mut scene = Scene::settled(cx, full(nested(outer, inner.clone())));
                has_focus(&mut scene, "inner label");
                scene.press("ctrl-a cmd-enter");
                assert_eq!(ran(&mut scene), (false, false), "no press in {outer}");
                scene.press(key);
                assert_eq!(
                    ran(&mut scene),
                    (true, false),
                    "{key} on {inner} in {outer}"
                );
            }
        }
    }
    let outer = view(
        "button_layout",
        "outer",
        merged(
            tapped("outer"),
            merged(json!({ "view": inner_button(off.clone()) }), off),
        ),
    );
    let mut scene = Scene::settled(cx, full(nested("linear_layout", outer)));
    has_focus(&mut scene, "inner label");
    scene.press("enter");
    assert_eq!(ran(&mut scene), (true, false), "in one that is off too");

    let words = json!({ "view": inner_button(json!({})), "content_description": "between" });
    let words = merged(words, json!({ "enabled": ["form_validation"] }));
    let between = view("button_layout", "between", words);
    let mut scene = Scene::settled(cx, full(nested("linear_layout", between)));
    has_focus(&mut scene, "inner label");
    scene.press("enter");
    assert_eq!(ran(&mut scene), (false, true), "on one that is in it");
}

/// In the Web SDK a container takes enter from a label button in it, but no space. A button that is
/// a real one of the browser makes a click of both.
#[gpui::test]
fn a_container_leaves_space_on_a_label_button_that_is_off(cx: &mut TestAppContext) {
    for (inner, is_native) in buttons_that_are_off(json!(["form_validation"])) {
        let place = json!({ "position": { "horizontal": "center", "vertical": "center" } });
        let item = merged(sized(json!("100%"), json!("100%"), inner.clone()), place);
        let outer = merged(
            view("container", "outer", tapped("outer")),
            json!({ "items": [item] }),
        );
        let said = |name: &str| visible_when(label(&format!("{name} ran")), name, json!("yes"));
        let needed = text_input("needed", "text", json!({ "required": true }));
        let outer = list("vertical", vec![sized(json!("100%"), json!(80), outer)]);
        let layout = with_state(form(vec![said("outer"), said("inner"), outer, needed]));
        for key in PRESSES {
            let mut scene = Scene::settled(cx, full(layout.clone()));
            has_focus(&mut scene, "inner label");
            scene.press(key);
            let runs = is_native || key.ends_with("enter");
            assert_eq!(ran(&mut scene), (runs, false), "{key} on {inner}");
        }
    }
}

/// A button for each way the Web SDK draws one, and whether that is a real one of the browser.
fn buttons_that_are_off(enabled: Value) -> [(Value, bool); 2] {
    let off = json!({ "enabled": enabled });
    let words = json!({ "view": label("Inner"), "content_description": "inner label" });
    let words = merged(words, tapped("inner"));
    [
        (inner_button(off.clone()), false),
        (view("button_layout", "inner", merged(words, off)), true),
    ]
}

/// Holds `key` for as many repeats as given.
fn hold(scene: &mut Scene<'_>, key: &'static str, repeats: usize) {
    let keystroke = Keystroke::parse(key).unwrap();
    for ix in 0..=repeats {
        scene.cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: ix > 0,
            prefer_character_input: false,
        });
    }
    scene.cx.simulate_event(KeyUpEvent { keystroke });
    scene.cx.run_until_parked();
}

/// The first press of a held key is one click on what the button is in. What a browser makes of the
/// rest is a click of a real button: one for each repeat of enter, one at the end of space.
#[gpui::test]
fn a_key_held_on_a_button_that_is_off(cx: &mut TestAppContext) {
    let runs = |is_native: bool, key: &str, repeats: usize| match key {
        _ if !is_native || repeats == 0 => 1,
        "space" => 2,
        _ => 1 + repeats,
    };
    for (inner, is_native) in buttons_that_are_off(json!(["form_validation"])) {
        for key in ["enter", "space"] {
            for repeats in [0, 1, 2, 5] {
                let mut scene =
                    Scene::settled(cx, full(nested("basic_toggle_layout", inner.clone())));
                has_focus(&mut scene, "inner label");
                hold(&mut scene, key, repeats);
                let is_on = scene.named("Around inner label")["toggled"].clone();
                let expected = runs(is_native, key, repeats) % 2 == 1;
                let case = format!("{key}, {repeats} repeats, on {inner}");
                let expected = if expected { "True" } else { "False" };
                assert_eq!(is_on, json!(expected), "{case}");
                assert_eq!(ran(&mut scene), (true, false), "{case}");
            }
        }
    }
}

/// The outer view is all that the form still needs, so that its press turns the inner button on.
fn turned_on_from_outside(inner: &Value) -> AirshipLayout {
    let rows = [label("Around"), inner.clone()];
    let rows = rows.map(|view| sized(json!("100%"), json!(40), view));
    let around = json!({ "required": true, "view": list("vertical", rows.to_vec()) });
    let around = merged(tapped("outer"), around);
    let around = view("basic_toggle_layout", "outer", around);
    let around = sized(json!("100%"), json!(80), around);
    let said = |name: &str| visible_when(label(&format!("{name} ran")), name, json!("yes"));
    let views = vec![said("outer"), said("inner"), list("vertical", vec![around])];
    full(with_state(form(views)))
}

#[gpui::test]
fn a_press_that_turns_the_button_on_does_not_press_it_too(cx: &mut TestAppContext) {
    for (inner, is_native) in buttons_that_are_off(json!(["form_validation"])) {
        for key in ["enter", "space", "shift-enter", "shift-space"] {
            for repeats in [0, 3] {
                let mut scene = Scene::settled(cx, turned_on_from_outside(&inner));
                has_focus(&mut scene, "inner label");
                hold(&mut scene, key, repeats);
                let case = format!("{key}, {repeats} repeats, on {inner}");
                let goes_on = is_native && repeats > 0;
                assert_eq!(ran(&mut scene), (true, goes_on), "{case}");
                hold(&mut scene, key, 0);
                assert_eq!(ran(&mut scene), (true, true), "{case}, and once more");
            }
        }
    }
}

/// A key on the outer one works after a click that the inner one has kept.
#[gpui::test]
fn a_kept_click_keeps_no_later_press(cx: &mut TestAppContext) {
    let layout = nested("button_layout", inner_button(json!({})));
    let mut scene = Scene::settled(cx, full(layout));
    scene.click("inner");
    scene.press("shift-tab enter");
    assert_eq!(ran(&mut scene), (true, true));
}

/// It is no click on the inner one, and the outer one had both ends of it.
#[gpui::test]
fn a_press_that_leaves_the_inner_button_is_a_click_on_the_outer_one(cx: &mut TestAppContext) {
    let layout = nested("button_layout", inner_button(json!({})));
    let mut scene = Scene::settled(cx, full(layout));
    let from = scene.at("inner").center();
    let to = scene.at("Around").center();
    scene.drag(from, to - from);
    assert_eq!(ran(&mut scene), (true, false));
}

#[gpui::test]
fn a_button_in_one_that_closes_the_scene_does_not_close_it(cx: &mut TestAppContext) {
    let inner = view(
        "container",
        "none",
        json!({ "items": [
        merged(
            sized(json!(100), json!(50), button("inner", json!({}))),
            json!({ "position": { "horizontal": "start", "vertical": "top" } }),
        ),
    ] }),
    );
    let outer = view(
        "button_layout",
        "outer",
        json!({ "button_click": ["dismiss"], "view": inner }),
    );
    let mut scene = Scene::settled(cx, full(outer));
    let start = scene.at("inner").origin;
    scene.click("inner");
    let reports = scene.reports();
    let taps = reports.iter().filter(|it| it[0] == "in_app_button_tap");
    let taps: Vec<_> = taps.map(|it| &it[1]["button_identifier"]).collect();
    assert_eq!(taps, ["inner"]);
    assert!(!scene.is_dismissed());
    scene.click_at(start + point(px(20.), px(80.)));
    scene.wait(1.);
    assert!(scene.is_dismissed());
}

/// Sends the parts of strokes in this order: `+enter` goes down, `=enter` repeats, `-enter` comes up.
/// `apart` is the time from one to the next.
fn strokes(scene: &mut Scene<'_>, parts: &'static str, apart: f64) {
    for part in parts.split(' ') {
        let (what, key) = part.split_at(1);
        let keystroke = Keystroke::parse(key).unwrap();
        if what == "-" {
            scene.cx.simulate_event(KeyUpEvent { keystroke });
        } else {
            scene.cx.simulate_event(KeyDownEvent {
                keystroke,
                is_held: what == "=",
                prefer_character_input: false,
            });
        }
        scene.cx.run_until_parked();
        scene.wait(apart);
    }
}

/// The names of the buttons that were tapped since the last time.
fn taps(scene: &mut Scene<'_>) -> Vec<String> {
    let reports = scene.reports().into_iter();
    let taps = reports.filter(|it| it[0] == "in_app_button_tap");
    let name = |it: Value| it[1]["button_identifier"].as_str().unwrap().to_owned();
    taps.map(name).collect()
}

fn is_on(scene: &mut Scene<'_>, name: &str) -> bool {
    scene.named(name)["toggled"] == "True"
}

const NAMED: &str = "the control";

fn control(kind: &str) -> Value {
    let word = || json!({ "view": label("Word") });
    let extra = match kind {
        "label_button" => json!({ "label": label("Word") }),
        "button_layout" => word(),
        "image_button" => {
            let image =
                json!({ "type": "icon", "icon": "close", "color": hex("#000000"), "scale": 1 });
            json!({ "image": image })
        }
        "checkbox_toggle_layout" => merged(word(), json!({ "reporting_value": "a" })),
        "toggle" | "checkbox" => {
            let color = json!({ "on": hex("#003366"), "off": hex("#dddddd") });
            let style = json!({ "type": "switch", "toggle_colors": color });
            json!({ "style": style, "reporting_value": "a" })
        }
        _ => word(),
    };
    let named = json!({ "content_description": NAMED });
    let view = view(kind, "control", merged(named, extra));
    match kind {
        "checkbox" | "checkbox_toggle_layout" => controller("checkbox_controller", view),
        _ => view,
    }
}

/// As in Edge. What is a `<button>` there also clicks when a key repeats.
#[gpui::test]
fn a_stroke_is_one_click_whatever_is_held_with_it(cx: &mut TestAppContext) {
    // The clicks on a box of the Web SDK, and on a `<button>`.
    let cases = [
        ("+enter -enter", [1, 1]),
        ("+space -space", [1, 1]),
        ("+shift-enter =enter -enter", [1, 2]),
        ("+shift-enter =shift-enter =enter =enter -enter", [1, 4]),
        ("+ctrl-enter =enter -enter", [1, 2]),
        ("+shift-space =space -space", [1, 2]),
        ("+ctrl-space =space =space -space", [1, 2]),
        ("+shift-enter -enter", [1, 1]),
        // The other key comes later.
        ("+enter -shift-enter", [1, 1]),
        ("+space -shift-space", [1, 1]),
        ("+enter =shift-enter -shift-enter", [1, 2]),
        ("+space =shift-space -shift-space", [1, 2]),
        // Another key ends.
        ("+enter -a -enter", [1, 1]),
        ("+space =space -a -space", [1, 2]),
        // It went down somewhere else.
        ("=enter =enter -enter", [0, 2]),
        ("=space -space", [0, 1]),
        ("-enter -space", [0, 0]),
    ];
    let kinds = [
        ("label_button", 0),
        ("toggle", 0),
        ("checkbox", 0),
        ("button_layout", 1),
        ("image_button", 1),
        ("basic_toggle_layout", 1),
        ("checkbox_toggle_layout", 1),
    ];
    for (kind, clicks) in kinds {
        let layout = full(form(vec![control(kind)]));
        let mut scene = Scene::settled(cx, layout);
        has_focus(&mut scene, NAMED);
        for (parts, expected) in cases {
            let case = format!("{parts} on {kind}");
            let was_on = is_on(&mut scene, NAMED);
            strokes(&mut scene, parts, 0.2);
            let expected = expected[clicks];
            if kind.contains("button") {
                assert_eq!(taps(&mut scene).len(), expected, "{case}");
            } else {
                let has_turned = is_on(&mut scene, NAMED) != was_on;
                assert_eq!(has_turned, expected % 2 == 1, "{case}");
            }
        }
    }
}

/// As in Edge, where only a `<button>` clicks again when the key repeats.
#[gpui::test]
fn the_end_of_another_key_does_not_press_what_the_held_key_turned_on(cx: &mut TestAppContext) {
    for (inner, is_native) in buttons_that_are_off(json!(["form_validation"])) {
        for parts in [
            "+enter -a =enter -enter",
            "+space -a =space -space",
            "+enter -space =enter -enter",
        ] {
            let mut scene = Scene::settled(cx, turned_on_from_outside(&inner));
            has_focus(&mut scene, "inner label");
            strokes(&mut scene, parts, 0.);
            assert_eq!(ran(&mut scene), (true, is_native), "{parts} on {inner}");
        }
    }
}

/// The Web SDK passes over a click on a button that comes less than 100 ms after the last one on it.
/// That click goes on to what the button is in.
#[gpui::test]
fn a_button_passes_over_a_click_that_comes_too_soon(cx: &mut TestAppContext) {
    let inside = |kind: &str| {
        let extra = json!({ "view": control("button_layout"), "content_description": "around" });
        full(form(vec![view(kind, "outer", extra)]))
    };
    let held = "+enter =enter =enter =enter -enter";
    let click_twice = |scene: &mut Scene<'_>, apart: f64| {
        scene.click("Word");
        scene.wait(apart);
        scene.click("Word");
    };

    let mut scene = Scene::settled(cx, full(form(vec![control("button_layout")])));
    has_focus(&mut scene, NAMED);
    strokes(&mut scene, held, 0.04);
    assert_eq!(taps(&mut scene), ["control"]);
    scene.wait(1.);
    strokes(&mut scene, held, 0.12);
    assert_eq!(taps(&mut scene), ["control"; 4]);

    // The outer one passes over all but the first that it gets.
    let mut scene = Scene::settled(cx, inside("button_layout"));
    has_focus(&mut scene, NAMED);
    strokes(&mut scene, held, 0.04);
    assert_eq!(taps(&mut scene), ["control", "outer"]);
    scene.wait(1.);
    click_twice(&mut scene, 0.04);
    assert_eq!(taps(&mut scene), ["control", "outer"], "by mouse");
    scene.wait(1.);
    click_twice(&mut scene, 0.12);
    assert_eq!(taps(&mut scene), ["control"; 2], "by mouse");

    let mut scene = Scene::settled(cx, inside("basic_toggle_layout"));
    has_focus(&mut scene, NAMED);
    strokes(&mut scene, held, 0.04);
    assert_eq!(taps(&mut scene), ["control"]);
    assert!(is_on(&mut scene, "around"), "it switched three times");
}

/// In the Web SDK a view that runs on a tap and is neither a control nor a container hears of the
/// repeats of a key that is held on anything in it, but not of the first press.
#[gpui::test]
fn a_held_key_runs_what_the_control_is_in(cx: &mut TestAppContext) {
    let around = |kind: &str, inner: Value| {
        let handler = view(kind, "outer", tapped("outer"));
        let inner = sized(json!("100%"), json!(80), inner);
        let shape = match kind {
            "linear_layout" => json!({ "direction": "vertical", "items": [inner] }),
            "scroll_layout" => {
                json!({ "direction": "vertical", "view": list("vertical", vec![inner]) })
            }
            "container" => {
                let place = json!({ "horizontal": "center", "vertical": "center" });
                json!({ "items": [merged(inner, json!({ "position": place }))] })
            }
            _ => unreachable!("{kind}"),
        };
        let outer = sized(json!("100%"), json!(100), merged(handler, shape));
        let ran = visible_when(label("outer ran"), "outer", json!("yes"));
        let ran = sized(json!("100%"), json!(20), ran);
        full(with_state(form(vec![list("vertical", vec![ran, outer])])))
    };
    let controls = [
        "label_button",
        "button_layout",
        "checkbox",
        "basic_toggle_layout",
    ];
    // What is pressed, and whether a stack or a scroll layout around it runs.
    let strokes_on_it = [
        ("+enter -enter", false),
        ("+space -space", false),
        ("+enter =enter", true),
        ("+space =space", true),
        ("+shift-enter =enter", true),
        ("=enter", true),
        ("+a =a -a", false),
    ];
    for kind in controls {
        for outer in ["linear_layout", "scroll_layout", "container"] {
            for (parts, runs) in strokes_on_it {
                let mut scene = Scene::settled(cx, around(outer, control(kind)));
                has_focus(&mut scene, NAMED);
                strokes(&mut scene, parts, 0.2);
                let runs = runs && outer != "container";
                let case = format!("{parts} on {kind} in {outer}");
                assert_eq!(scene.has("outer ran"), runs, "{case}");
            }
        }
    }

    // A button in between keeps clicks, but not repeats, and does not hear of them itself.
    let between = view(
        "button_layout",
        "between",
        json!({ "view": control("label_button"), "content_description": "between" }),
    );
    let mut scene = Scene::settled(cx, around("linear_layout", between));
    has_focus(&mut scene, NAMED);
    strokes(&mut scene, "+enter =enter", 0.2);
    assert!(scene.has("outer ran"));
    assert_eq!(taps(&mut scene), ["control"]);

    let field = text_input("field", "text", json!({}));
    let mut scene = Scene::settled(cx, around("linear_layout", field));
    scene.click("field");
    assert_eq!(scene.focused_role(), "TextInput");
    strokes(&mut scene, "+space =space", 0.2);
    assert!(!scene.has("outer ran"), "a field keeps its keys");

    let numbers = json!({
        "type": "number_range", "start": 1, "end": 3, "spacing": 20, "bindings": bindings(),
    });
    let score = merged(tapped("outer"), json!({ "style": numbers }));
    let ran = visible_when(label("outer ran"), "outer", json!("yes"));
    let views = vec![ran, view("score", "outer", score)];
    let mut scene = Scene::settled(cx, full(with_state(form(views))));
    has_focus(&mut scene, "1");
    strokes(&mut scene, "+enter =enter -enter +space =space -space", 0.2);
    assert!(!scene.has("outer ran"), "a score with a tap of its own");
}
