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
