//! Which view a press is for.

use gpui::{Modifiers, MouseButton, TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full};

fn boxed(items: Vec<Value>) -> Value {
    json!({ "type": "container", "items": items })
}

/// `view` in the upper left corner of a container.
fn placed(width: Value, height: Value, view: Value) -> Value {
    let place = json!({ "position": { "horizontal": "start", "vertical": "top" } });
    merged(sized(width, height, view), place)
}

fn filling(view: Value) -> Value {
    placed(json!("100%"), json!("100%"), view)
}

/// A button as large as the scene, with `items` over it.
fn under(items: Vec<Value>) -> Value {
    let mut all = vec![filling(button("under", json!({})))];
    all.extend(items);
    boxed(all)
}

/// The buttons that reported a tap.
fn taps(scene: &mut Scene<'_>) -> Vec<String> {
    let reports = scene.reports().into_iter();
    let taps = reports.filter(|it| it[0] == "in_app_button_tap");
    taps.map(|it| it[1]["button_identifier"].as_str().unwrap().to_owned())
        .collect()
}

#[gpui::test]
fn a_view_keeps_presses_from_what_it_covers(cx: &mut TestAppContext) {
    let clear = || json!({ "type": "empty_view" });
    let small = || placed(json!(10), json!(10), clear());
    let covers = [
        ("colour", empty("#FFFFFF")),
        ("nothing to see", clear()),
        ("words", label("Words")),
        ("a box with little in it", boxed(vec![small()])),
        (
            "a list with little in it",
            list("vertical", vec![sized(json!(10), json!(10), clear())]),
        ),
        (
            "round",
            merged(empty("#FFFFFF"), json!({ "border": { "radius": 200 } })),
        ),
    ];
    for (name, cover) in covers {
        let mut scene = Scene::settled(cx, full(under(vec![filling(cover)])));
        let area = scene.at("under");
        for spot in [area.center(), area.origin + point(px(20.), px(20.))] {
            scene.click_at(spot);
        }
        assert_eq!(taps(&mut scene), [""; 0], "{name}");
    }
}

#[gpui::test]
fn a_view_that_covers_a_part_leaves_the_rest(cx: &mut TestAppContext) {
    let cover = placed(json!(50), json!(50), empty("#FFFFFF"));
    let mut scene = Scene::settled(cx, full(under(vec![cover])));
    let start = scene.at("under").origin;
    let on_cover = start + point(px(20.), px(20.));
    let beside = start + point(px(80.), px(20.));
    scene.click_at(beside);
    assert_eq!(taps(&mut scene), ["under"]);
    scene.drag(on_cover, beside - on_cover);
    scene.drag(beside, on_cover - beside);
    assert_eq!(taps(&mut scene), [""; 0]);
    scene.wait(0.1);
    scene.click_at(beside);
    assert_eq!(taps(&mut scene), ["under"]);
}

#[gpui::test]
fn a_margin_covers_along_the_axes_on_which_the_size_is_a_part(cx: &mut TestAppContext) {
    let sizes = [
        (json!(50), false),
        (json!("auto"), false),
        (json!("100%"), true),
    ];
    for (width, covers_beside) in &sizes {
        for (height, covers_above) in &sizes {
            let margin = json!({ "margin": { "top": 60, "bottom": 0, "start": 60, "end": 0 } });
            let words = label("Some words here");
            let cover = merged(placed(width.clone(), height.clone(), words), margin);
            let mut scene = Scene::settled(cx, full(under(vec![cover])));
            let start = scene.at("under").origin;
            for (spot, is_covered) in [
                (point(px(20.), px(65.)), *covers_beside),
                (point(px(65.), px(20.)), *covers_above),
            ] {
                scene.wait(0.1);
                scene.click_at(start + spot);
                assert_eq!(
                    taps(&mut scene).is_empty(),
                    is_covered,
                    "{width} by {height} at {spot:?}"
                );
            }
        }
    }
}

#[gpui::test]
fn an_item_that_is_pulled_over_another_covers_it(cx: &mut TestAppContext) {
    let pulled = json!({ "margin": { "top": -30, "bottom": 0, "start": 0, "end": 0 } });
    let clear = json!({ "type": "empty_view" });
    let items = vec![
        sized(json!(100), json!(60), button("under", json!({}))),
        merged(sized(json!(100), json!(60), clear), pulled),
    ];
    let mut scene = Scene::settled(cx, full(list("vertical", items)));
    let start = scene.at("under").origin;
    scene.click_at(start + point(px(20.), px(40.)));
    assert_eq!(taps(&mut scene), [""; 0]);
    scene.click_at(start + point(px(20.), px(20.)));
    assert_eq!(taps(&mut scene), ["under"]);
}

#[gpui::test]
fn the_uppermost_button_takes_the_press_and_so_does_what_is_around_it(cx: &mut TestAppContext) {
    let inner = boxed(vec![
        filling(empty("#EEEEEE")),
        placed(json!(100), json!(50), button("inner", json!({}))),
    ]);
    let around = json!({
        "type": "button_layout", "identifier": "around",
        "reporting_metadata": {}, "view": inner,
    });
    let mut scene = Scene::settled(cx, full(under(vec![filling(around)])));
    let start = scene.at("under").origin;
    scene.click_at(start + point(px(20.), px(80.)));
    assert_eq!(taps(&mut scene), ["around"]);
}

#[gpui::test]
fn a_covered_button_still_works_with_the_keyboard(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, full(under(vec![filling(empty("#FFFFFF"))])));
    scene.press("tab enter");
    assert_eq!(taps(&mut scene), ["under"]);
}

#[gpui::test]
fn a_covered_field_takes_no_focus(cx: &mut TestAppContext) {
    let field = text_input("field", "text", json!({ "content_description": "Field" }));
    // It has the focus when the scene opens.
    let first = filling(button("first", json!({})));
    let covered = boxed(vec![
        first.clone(),
        filling(field.clone()),
        filling(json!({ "type": "empty_view" })),
    ]);
    for (view, expected) in [(boxed(vec![first, filling(field)]), true), (covered, false)] {
        let view = json!({
            "type": "form_controller", "identifier": "survey",
            "submit": "submit_event", "view": view,
        });
        let mut scene = Scene::settled(cx, full(view));
        let before = scene.focused();
        scene.click("field");
        assert_eq!(scene.focused() != before, expected);
    }
}

#[gpui::test]
fn no_press_in_a_corner_that_is_cut_off(cx: &mut TestAppContext) {
    let round = json!({ "border": { "radius": 40 } });
    let own = placed(json!(100), json!(100), button("own", round.clone()));
    let inside = boxed(vec![filling(button("inside", json!({})))]);
    let around = placed(json!(100), json!(100), merged(inside, round));
    for (name, item) in [("own", own), ("inside", around)] {
        let mut scene = Scene::settled(cx, full(boxed(vec![item])));
        let area = scene.at(name);
        for corner in [
            area.origin + point(px(4.), px(4.)),
            area.top_right() + point(px(-4.), px(4.)),
            area.bottom_left() + point(px(4.), px(-4.)),
            area.bottom_right() - point(px(4.), px(4.)),
        ] {
            scene.click_at(corner);
        }
        assert_eq!(taps(&mut scene), [""; 0], "{name}");
        scene.click_at(area.origin + point(px(14.), px(14.)));
        assert_eq!(taps(&mut scene), [name]);
    }
}

/// The page is around the button, so it has what the button leaves.
#[gpui::test]
fn a_press_in_a_corner_that_is_cut_off_is_a_tap_of_the_page(cx: &mut TestAppContext) {
    let round = json!({ "border": { "radius": 40 } });
    let own = placed(json!(100), json!(100), button("own", round));
    let gestures =
        json!([{ "type": "tap", "identifier": "tap", "location": "any", "behavior": {} }]);
    let pages = vec![json!({ "identifier": "one", "view": boxed(vec![own]) })];
    let story = tour(json!({ "gestures": gestures }), pages, vec![]);
    let mut scene = Scene::settled(cx, full(story));
    let area = scene.at("own");
    scene.click_at(area.origin + point(px(4.), px(4.)));
    let page_taps = |scene: &mut Scene<'_>| {
        let reports = scene.reports().into_iter();
        reports.filter(|it| it[0] == "in_app_gesture").count()
    };
    assert_eq!(page_taps(&mut scene), 1);
    scene.click_at(area.center());
    assert_eq!(page_taps(&mut scene), 0);
}

#[gpui::test]
fn a_covered_pager_is_not_dragged(cx: &mut TestAppContext) {
    let pages = || vec![page("one", json!({})), page("two", json!({}))];
    let with_cover = |cover: Option<Value>| {
        let pager = json!({ "type": "pager", "items": pages() });
        let mut items = vec![filling(pager)];
        items.extend(cover.map(filling));
        full(json!({
            "type": "pager_controller", "identifier": "tour", "view": boxed(items),
        }))
    };
    for (cover, expected) in [(None, 1), (Some(json!({ "type": "empty_view" })), 0)] {
        let mut scene = Scene::settled(cx, with_cover(cover));
        let middle = scene.at("panel").center();
        let end = scene.pull(middle, &[(-60., 0., 20), (-200., 0., 20)]);
        scene.release(end);
        let swipes = scene.reports().into_iter();
        let swipes = swipes.filter(|it| it[0] == "in_app_page_swipe").count();
        assert_eq!(swipes, expected);
    }
}

#[gpui::test]
fn a_click_on_a_covered_button_leaves_the_press_in_another_window_alone(cx: &mut TestAppContext) {
    let view = || {
        let cover = placed(json!(100), json!(40), empty("#336699"));
        under(vec![cover])
    };
    let mut other = cx.clone();
    let mut one = Scene::settled(cx, full(view()));
    let mut two = Scene::settled(&mut other, full(view()));
    let start = one.at("under").origin;
    let (covered, free) = (point(px(20.), px(20.)), point(px(200.), px(200.)));
    for between in [free, covered] {
        let held = start + free;
        let none = Modifiers::none();
        two.cx.simulate_mouse_down(held, MouseButton::Left, none);
        one.click_at(start + between);
        two.wait(0.1);
        two.release(held);
        assert_eq!(taps(&mut two), ["under"], "{between:?}");
    }
    assert_eq!(taps(&mut one), ["under"]);
}

/// A toggle over a button, in the upper left corner.
fn toggle(size: (f32, f32), style: Value, border: Value) -> Value {
    let toggle = json!({
        "type": "toggle", "identifier": "own", "content_description": "own",
        "style": style, "border": border,
    });
    form(under(vec![placed(json!(size.0), json!(size.1), toggle)]))
}

fn form(view: Value) -> Value {
    json!({ "type": "form_controller", "identifier": "f", "submit": "submit_event", "view": view })
}

fn switch_style() -> Value {
    let colors = json!({ "on": hex("#00AA00"), "off": hex("#AAAAAA") });
    json!({ "type": "switch", "toggle_colors": colors })
}

/// Chromium was asked for each of these places. The figure of a switch is a square of 32 points in
/// every size of the toggle, and that of the other style is as wide as the inside of the toggle.
/// The box of the toggle keeps the presses in its corners from the button below.
#[gpui::test]
fn a_toggle_takes_presses_in_its_round_shape_and_on_its_whole_figure(cx: &mut TestAppContext) {
    let round = |radius: f32, width: f32| json!({ "radius": radius, "stroke_width": width });
    let corners = json!({
        "corner_radius":
            { "top_left": 45, "top_right": 0, "bottom_left": 20, "bottom_right": 50 },
        "stroke_width": 2,
    });
    let cases = [
        (
            ((100., 100.), switch_style(), round(30., 2.)),
            vec![(4., 4.), (33., 33.), (50., 95.)],
            vec![(95., 4.), (4., 95.), (95., 95.)],
        ),
        (
            ((100., 100.), switch_style(), corners),
            vec![(4., 4.), (95., 4.)],
            vec![(91., 91.)],
        ),
        (
            ((50., 50.), switch_style(), round(25., 2.)),
            vec![(2.5, 2.5), (33., 3.), (3., 33.), (33., 33.), (48., 25.)],
            vec![(47., 3.), (3., 47.)],
        ),
        (
            ((24., 24.), switch_style(), json!({})),
            vec![(1., 1.), (30., 1.), (28., 12.), (12., 28.), (30., 30.)],
            vec![(33., 10.), (10., 33.)],
        ),
        (
            ((24., 24.), switch_style(), round(12., 2.)),
            vec![(30., 30.), (16., 29.), (33., 10.), (28., 12.)],
            vec![(1., 1.), (30., 1.), (1., 30.)],
        ),
        (
            ((40., 14.), box_style(), json!({})),
            vec![(20., 7.), (20., 17.), (38., 38.), (2., 38.)],
            vec![(20., 41.)],
        ),
        (
            ((40., 14.), box_style(), round(7., 2.)),
            vec![(3., 3.), (20., 17.), (36., 36.), (3., 36.)],
            vec![(1., 1.), (38.5, 20.), (20., 38.5)],
        ),
    ];
    for ((size, style, border), on_it, beside) in cases {
        let case = format!("{size:?} {border}");
        let mut scene = Scene::settled(cx, full(toggle(size, style, border)));
        let start = scene.at("own").origin;
        let mut is_on = false;
        let spots = on_it.into_iter().map(|spot| (spot, true));
        for ((x, y), is_for_it) in spots.chain(beside.into_iter().map(|spot| (spot, false))) {
            scene.wait(0.1);
            scene.click_at(start + point(px(x), px(y)));
            is_on ^= is_for_it;
            let expected = if is_on { "true" } else { "false" };
            let toggled = scene.named("own")["toggled"].to_string().to_lowercase();
            assert!(toggled.contains(expected), "{case} at {x}, {y}: {toggled}");
            let is_below = !is_for_it && (x > size.0 || y > size.1);
            assert_eq!(!taps(&mut scene).is_empty(), is_below, "{case} at {x}, {y}");
        }
    }
}

/// A click is for what is under the press and under the release.
#[gpui::test]
fn a_press_that_begins_or_ends_on_the_rest_of_a_figure_is_none_on_what_is_below(
    cx: &mut TestAppContext,
) {
    let mut scene = Scene::settled(cx, full(toggle((24., 24.), switch_style(), json!({}))));
    let start = scene.at("own").origin;
    let (on_figure, beside) = (point(px(28.), px(12.)), point(px(80.), px(80.)));
    scene.drag(start + on_figure, beside - on_figure);
    scene.drag(start + beside, on_figure - beside);
    assert_eq!(taps(&mut scene), [""; 0]);
    scene.click_at(start + beside);
    assert_eq!(taps(&mut scene), ["under"]);
}

/// Chromium was asked for each of these places. The figure is 32 points high, and its toggle 16.
#[gpui::test]
fn what_comes_after_a_toggle_keeps_presses_from_its_figure(cx: &mut TestAppContext) {
    let next = [
        ("words", label("Words"), json!({}), false),
        (
            "nothing to see",
            json!({ "type": "empty_view" }),
            json!({}),
            false,
        ),
        (
            "words with a gap before",
            label("Words"),
            json!({ "margin": { "top": 12 } }),
            true,
        ),
    ];
    for style in [switch_style(), box_style()] {
        for (name, view, place, is_for_toggle) in &next {
            let own = json!({
                "type": "toggle", "identifier": "own", "content_description": "own",
                "style": style,
            });
            let view = merged(sized(json!("100%"), json!(40), view.clone()), place.clone());
            let items = vec![sized(json!(40), json!(16), own), view];
            let mut scene = Scene::settled(cx, full(form(list("vertical", items))));
            let start = scene.at("own").origin;
            let mut is_on_after_click = |down: f32| {
                scene.wait(0.1);
                scene.click_at(start + point(px(16.), px(down)));
                let toggled = scene.named("own")["toggled"].to_string().to_lowercase();
                toggled.contains("true")
            };
            let case = format!("{name} after a {}", style["type"]);
            assert_eq!(
                is_on_after_click(26.),
                *is_for_toggle,
                "below the toggle, {case}"
            );
            assert_ne!(
                is_on_after_click(8.),
                *is_for_toggle,
                "on the toggle, {case}"
            );
        }
    }
}
