//! A panel that is lower than its layout, against what the Web SDK 2.25.2 was seen to do in Chromium.

use gpui::{TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

const RED: u32 = 0xff0000;
const GREEN: u32 = 0x00ff00;
const BLUE: u32 = 0x0000ff;

fn row(height: impl Into<Value>, view: Value) -> Value {
    sized(json!("100%"), height.into(), view)
}

/// A red, a green and a blue row, 80 points each.
fn rows() -> Value {
    let colors = ["#FF0000", "#00FF00", "#0000FF"];
    list("vertical", colors.map(|it| row(80, empty(it))).to_vec())
}

/// In the middle of a window of 480 by 640, or at its lower edge.
fn open<'a>(cx: &'a mut TestAppContext, kind: &str, size: Value, view: Value) -> Scene<'a> {
    let placement = json!({ "size": size });
    let layout = layout(&match kind {
        "banner" => {
            let bottom = json!({ "horizontal": "center", "vertical": "bottom" });
            let placement = merged(placement, json!({ "position": bottom }));
            let placement = json!({ "default_placement": placement });
            banner("bottom", placement, view)
        }
        _ => modal(placement, json!({}), view),
    });
    let mut scene = Scene::settled(cx, layout);
    scene.resize_window(480., 640.);
    scene.wait(0.5);
    scene
}

fn low() -> Value {
    json!({ "width": 300, "height": "auto", "max_height": 120 })
}

/// How far the layout is moved, by what is left of the first rows.
fn gone(scene: &mut Scene<'_>) -> f32 {
    match scene.boxes("panel", RED).first() {
        Some(red) => 80. - red[3],
        None => 160. - scene.boxes("panel", GREEN)[0][3],
    }
}

#[gpui::test]
fn a_banner_scrolls_what_is_higher_than_its_limit(cx: &mut TestAppContext) {
    let mut scene = open(cx, "banner", low(), rows());
    let panel = scene.at("panel");
    assert_eq!(panel.size, gpui::size(px(300.), px(120.)));
    assert_eq!(scene.boxes("panel", RED), [[0., 0., 285., 80.]]);
    assert_eq!(scene.at("scrollbar").size.width, px(15.));
    scene.wheel(panel.center(), point(px(0.), px(-70.)));
    assert_eq!(scene.boxes("panel", RED), [[0., 0., 285., 10.]]);
    scene.wheel(panel.center(), point(px(0.), px(-500.)));
    assert_eq!(scene.boxes("panel", BLUE), [[0., 40., 285., 80.]]);
    assert!(!scene.is_dismissed());
}

/// The bar is beside a layout that says itself how wide the banner is.
#[gpui::test]
fn the_bar_makes_a_banner_wider_that_is_as_wide_as_its_layout(cx: &mut TestAppContext) {
    let size = json!({ "width": "auto", "height": "auto", "max_height": 120 });
    let view = json!({ "type": "container", "items": [{
        "position": { "horizontal": "center", "vertical": "center" },
        "size": { "width": 200, "height": "auto" }, "view": rows(),
    }] });
    let mut scene = open(cx, "banner", size, view);
    assert_eq!(scene.at("panel").size.width, px(215.));
    assert_eq!(scene.boxes("panel", RED), [[0., 0., 200., 80.]]);
}

/// Nothing else in the banner takes the keys.
#[gpui::test]
fn the_keyboard_scrolls_a_banner_without_a_control(cx: &mut TestAppContext) {
    let mut scene = open(cx, "banner", low(), rows());
    scene.press("tab space");
    scene.wait(0.5);
    assert_eq!(gone(&mut scene), 105.);
    scene.press("home");
    scene.wait(0.5);
    assert_eq!(gone(&mut scene), 0.);
}

#[gpui::test]
fn only_a_banner_as_high_as_its_layout_scrolls(cx: &mut TestAppContext) {
    let size = |height: Value| json!({ "width": 300, "height": height });
    let cases = [
        ("banner", size(json!(120))),
        ("banner", size(json!("20%"))),
        (
            "banner",
            merged(size(json!("auto")), json!({ "max_height": 240 })),
        ),
        ("modal", low()),
    ];
    for (kind, size) in cases {
        let what = format!("{kind} {size}");
        let mut scene = open(cx, kind, size, rows());
        assert!(!scene.has("scrollbar"), "{what}");
        let middle = scene.at("panel").center();
        scene.wheel(middle, point(px(0.), px(-70.)));
        assert_eq!(gone(&mut scene), 0., "{what}");
    }
}

/// As a box that cuts its content does in a browser.
#[gpui::test]
fn a_panel_shows_the_control_that_gets_the_focus(cx: &mut TestAppContext) {
    let view = || {
        let ok = |name| row(40, button(name, json!({})));
        let gap = || row(100, empty("#FF0000"));
        list("vertical", vec![gap(), ok("one"), gap(), ok("two")])
    };
    for kind in ["modal", "banner"] {
        let mut scene = open(cx, kind, low(), view());
        let from_top =
            |scene: &mut Scene<'_>, id| f32::from(scene.at(id).top() - scene.at("panel").top());
        let press = |scene: &mut Scene<'_>, key| {
            scene.press(key);
            scene.wait(0.1);
        };
        if kind == "banner" {
            assert_eq!(from_top(&mut scene, "one"), 100., "it leaves the focus");
            press(&mut scene, "tab");
        }
        assert_eq!(from_top(&mut scene, "one"), 80., "{kind}");
        press(&mut scene, "tab");
        assert_eq!(from_top(&mut scene, "two"), 80., "{kind}");
        press(&mut scene, "shift-tab");
        assert_eq!(from_top(&mut scene, "one"), 40., "{kind}: in the middle");
    }
}

fn scrolling(view: Value) -> Value {
    json!({ "type": "scroll_layout", "direction": "vertical", "view": view })
}

/// The Web SDK takes no room at all for a room that it has not measured yet.
#[gpui::test]
fn a_scroll_layout_without_any_room_is_as_high_as_its_content(cx: &mut TestAppContext) {
    // The room for it, and where the end of its last row is.
    for (fixed, blue) in [
        (60, [0., 0., 285., 60.]),
        (80, [0., 0., 285., 40.]),
        (40, [0., 40., 285., 40.]),
    ] {
        let end = || row(fixed, empty("#112233"));
        let view = list(
            "vertical",
            vec![end(), row("auto", scrolling(rows())), end()],
        );
        let mut scene = open(cx, "banner", low(), view);
        let middle = scene.at("panel").center();
        assert!(scene.has("scrollbar"));
        for _ in 0..3 {
            scene.wheel(middle, point(px(0.), px(-1000.)));
        }
        assert_eq!(scene.boxes("panel", BLUE), [blue], "{fixed}");
    }
}

/// The Web SDK measures the room of a scroll layout by the window, also where the panel is lower.
#[gpui::test]
fn a_panel_of_a_stated_height_cuts_a_scroll_layout(cx: &mut TestAppContext) {
    let end = || row(20, empty("#112233"));
    for (height, long, right) in [
        (json!(120), 80, 300.),
        (json!("20%"), 80, 300.),
        (json!(120), 700, 285.),
    ] {
        let view = list(
            "vertical",
            vec![row(80, empty("#FF0000")), row(long, empty("#00FF00"))],
        );
        let view = list("vertical", vec![end(), row("auto", scrolling(view)), end()]);
        let size = json!({ "width": 300, "height": height });
        let what = format!("{size} {long}");
        let mut scene = open(cx, "banner", size, view);
        assert_eq!(scene.boxes("panel", RED), [[0., 20., right, 80.]], "{what}");
        let middle = scene.at("panel").center();
        scene.wheel(middle, point(px(0.), px(-1000.)));
        let is_moved = scene.boxes("panel", RED).is_empty();
        assert_eq!(is_moved, long == 700, "{what}");
    }
}

/// The Web SDK counts the boxes beside a scroll layout in whole pixels, but not the panel.
#[gpui::test]
fn a_scroll_layout_gets_what_whole_pixels_leave(cx: &mut TestAppContext) {
    let tall = || row(900, empty("#FF0000"));
    let view = list(
        "vertical",
        vec![
            row(200.4, empty("#112233")),
            row(20.4, empty("#112233")),
            row("auto", scrolling(list("vertical", vec![tall()]))),
            row(100.4, empty("#00FF00")),
            row(130.4, empty("#0000FF")),
        ],
    );
    let size = json!({ "width": 300, "height": "auto" });
    let mut scene = open(cx, "modal", size, view);
    scene.cx.update(|window, _| {
        window.set_scale_factor(1.);
        window.refresh();
    });
    let tops = [RED, GREEN, BLUE].map(|color| scene.boxes("shade", color)[0][1]);
    assert_eq!(tops, [220., 410., 510.]);
}

/// On opening, a modal focuses the first thing in it that takes the keys.
#[gpui::test]
fn a_modal_shows_the_scroll_layout_that_it_focuses(cx: &mut TestAppContext) {
    let end = || row(80, empty("#112233"));
    let view = list(
        "vertical",
        vec![end(), row("auto", scrolling(rows())), end()],
    );
    let mut scene = open(cx, "modal", low(), view);
    assert_eq!(scene.boxes("panel", RED), [[0., 0., 300., 80.]]);
}

/// The panel is 330.5 points wide, which GPUI makes 330. The rows are counted from where it is.
#[gpui::test]
fn a_part_of_a_pixel_in_the_least_width_of_a_modal_is_kept(cx: &mut TestAppContext) {
    let size = json!({ "width": "auto", "height": "auto", "min_width": 330.5 });
    let margin = json!({ "start": 20.3, "end": 1.1 });
    let view = json!({ "type": "container", "items": [{
        "position": { "horizontal": "center", "vertical": "center" },
        "size": { "width": 287, "height": "auto" }, "view": rows(),
    }] });
    let placement = json!({ "size": size, "margin": margin });
    let mut scene = Scene::settled(cx, layout(&modal(placement, json!({}), view)));
    scene.resize_window(701., 333.);
    scene.wait(0.5);
    scene.cx.update(|window, _| {
        window.set_scale_factor(1.);
        window.refresh();
    });
    let red = scene.boxes("shade", RED)[0];
    assert_eq!([red[0], red[2]], [217., 287.]);
}

/// Only the focus on opening brings it into view, not a press on what is partly out of sight.
#[gpui::test]
fn a_press_on_what_had_the_first_focus_moves_nothing(cx: &mut TestAppContext) {
    let ok = |name| row(40, button(name, json!({})));
    let gap = || row(65, empty("#FF0000"));
    let view = list("vertical", vec![ok("one"), gap(), ok("two"), gap()]);
    let mut scene = open(cx, "modal", low(), view);
    let panel = scene.at("panel");
    let top = |scene: &mut Scene<'_>| scene.at("one").top() - panel.top();
    scene.press("tab");
    scene.wait(0.1);
    let before = top(&mut scene);
    assert_eq!(before, px(-25.));
    scene.click_at(panel.origin + point(px(150.), px(8.)));
    scene.wait(0.1);
    assert_eq!(scene.focused(), "one label");
    assert_eq!(top(&mut scene), before);
}

fn pages() -> Value {
    let pager = json!({ "type": "pager", "items": [
        { "identifier": "a", "view": empty("#00FF00") },
        { "identifier": "b", "view": empty("#0000FF") },
    ] });
    json!({ "type": "pager_controller", "identifier": "pages", "view": pager })
}

/// The dialog gives the focus to the pager and shows it, and then the page takes the focus.
#[gpui::test]
fn a_modal_shows_the_pager_that_it_focuses(cx: &mut TestAppContext) {
    let view = list(
        "vertical",
        vec![row(200, empty("#FF0000")), row(60, pages())],
    );
    let mut scene = open(cx, "modal", low(), view);
    assert_eq!(scene.boxes("panel", GREEN), [[0., 60., 300., 60.]]);
}

/// A page that takes the focus by itself moves nothing, also if a key turned it. Tab does.
#[gpui::test]
fn only_tab_brings_a_page_into_view(cx: &mut TestAppContext) {
    let next = button("next", json!({ "button_click": ["pager_next"] }));
    let pager = pages()["view"].clone();
    let rows = vec![
        row(60, pager),
        row(200, empty("#FF0000")),
        row(40, next),
        row(40, empty("#112233")),
    ];
    let view = json!({
        "type": "pager_controller", "identifier": "pages", "view": list("vertical", rows),
    });
    let mut scene = open(cx, "banner", low(), view);
    assert_eq!(scene.boxes("panel", GREEN), [[0., 0., 285., 60.]]);
    scene.press("tab");
    scene.wait(0.1);
    let shown = scene.at("next");
    assert!(scene.boxes("panel", GREEN).is_empty());
    scene.press("enter");
    scene.wait(1.);
    assert_eq!(scene.at("next"), shown);
    scene.press("shift-tab");
    scene.wait(0.1);
    assert_eq!(scene.boxes("panel", BLUE), [[0., 0., 285., 60.]]);
}

/// The web gives no key to what is no control but can be tapped.
#[gpui::test]
fn a_box_with_a_tap_does_not_get_the_first_focus(cx: &mut TestAppContext) {
    let view = || {
        let tap = json!([{ "type": "tap", "state_actions": [{ "type": "set", "key": "k", "value": "x" }] }]);
        let tapped = merged(empty("#00FF00"), json!({ "event_handlers": tap }));
        let tapped = json!({ "type": "state_controller", "view": tapped });
        let rows = vec![
            row(200, empty("#FF0000")),
            row(40, tapped),
            row(60, empty("#0000FF")),
        ];
        list("vertical", rows)
    };
    let mut scene = open(cx, "modal", low(), view());
    assert_eq!(scene.boxes("panel", RED), [[0., 0., 300., 120.]]);
    scene.press("tab");
    scene.wait(0.1);
    assert_eq!(
        scene.boxes("panel", GREEN),
        [[0., 40., 300., 40.]],
        "tab gets to it"
    );
    // The banner can scroll, so it comes before what the web does not stop at.
    let mut scene = open(cx, "banner", low(), view());
    scene.press("tab");
    scene.wait(0.1);
    assert_eq!(scene.focused_role(), "Region");
    assert_eq!(scene.boxes("panel", RED), [[0., 0., 285., 120.]]);
}

#[gpui::test]
fn a_banner_is_no_tab_stop_once_it_shows_all(cx: &mut TestAppContext) {
    let position = json!({ "horizontal": "center", "vertical": "bottom" });
    let of = |size: Value| json!({ "size": size, "position": position });
    let placement = json!({
        "default_placement": of(json!({ "width": 300, "height": "auto" })),
        "placement_selectors": [{ "orientation": "portrait", "placement": of(low()) }],
    });
    for widths in [&[480.][..], &[480., 900.], &[480., 900., 480.]] {
        let layout = layout(&banner("bottom", placement.clone(), rows()));
        let mut scene = Scene::settled(cx, layout);
        for width in widths {
            scene.resize_window(*width, 640.);
            scene.wait(0.5);
        }
        let is_cut = widths.last() == Some(&480.);
        assert_eq!(scene.has("scrollbar"), is_cut, "{widths:?}");
        scene.press("tab");
        scene.wait(0.1);
        assert_eq!(scene.focused_role() == "Region", is_cut, "{widths:?}");
    }
}
