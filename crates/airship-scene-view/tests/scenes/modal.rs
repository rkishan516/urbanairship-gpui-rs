//! A modal has the window for itself until it is closed.

use airship_layout::model::AirshipLayout;
use airship_layout::report::Resolution;
use gpui::{Background, TestAppContext, point, px, size};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full, layout};

fn dialog(extra: Value) -> AirshipLayout {
    let placement = json!({
        "size": { "width": 300, "height": 200 }, "shade_color": hex("#000000"),
        "background_color": hex("#FFFFFF"),
    });
    let close = json!({ "button_click": ["dismiss"] });
    let view = column(vec![
        label("Question"),
        text_input("name", "text", json!({})),
        button("yes", json!({})),
        button("no", close),
    ]);
    layout(&modal(placement, extra, view))
}

#[gpui::test]
fn focus_goes_round_inside(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, dialog(json!({})));
    scene.press("tab");
    assert_eq!(scene.focused(), "yes label");
    scene.press("tab");
    assert_eq!(scene.focused(), "no label");
    scene.press("tab tab");
    assert_eq!(scene.focused(), "yes label", "the app is left out");
    scene.press("shift-tab shift-tab");
    assert_eq!(scene.focused(), "no label");
}

/// GPUI cannot take what is behind a dialog from assistive technology, which
/// can put the focus there.
#[gpui::test]
fn focus_comes_back_from_what_is_behind_it(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, dialog(json!({})));
    scene.page.update(scene.cx, |page, cx| {
        page.has_second_stop = true;
        cx.notify();
    });
    scene.cx.run_until_parked();
    scene.cx.update(|window, cx| {
        window.blur(cx);
        window.focus_next(cx);
    });
    assert_eq!(scene.focused(), "Host");
    scene.press("tab tab");
    assert_eq!(scene.focused(), "yes label", "after the text field");
}

#[gpui::test]
fn focus_returns_to_the_app(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, dialog(json!({})));
    scene.press("escape");
    scene.wait(0.5);
    assert!(scene.is_dismissed());
    scene.press("enter");
    assert_eq!(scene.page.read_with(scene.cx, |page, _| page.clicks), 1);
}

#[gpui::test]
fn focus_goes_on_in_the_app_if_it_came_from_what_is_gone(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, dialog(json!({})));
    scene.page.update(scene.cx, |page, cx| {
        page.has_host = false;
        page.has_second_stop = true;
        cx.notify();
    });
    scene.cx.run_until_parked();
    scene.press("escape");
    scene.wait(0.5);
    assert!(scene.is_dismissed());
    assert_eq!(scene.focused(), "Second");
}

#[gpui::test]
fn the_app_behind_gets_no_clicks(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, dialog(json!({})));
    scene.wait(0.5);
    scene.click("host");
    assert_eq!(scene.page.read_with(scene.cx, |page, _| page.clicks), 0);
    assert!(
        !scene.is_dismissed(),
        "it does not close by a click outside"
    );
    assert_eq!(scene.names_of("Dialog"), ["Question"]);
}

#[gpui::test]
fn a_click_outside_can_close_it(cx: &mut TestAppContext) {
    let extra = json!({ "dismiss_on_touch_outside": true });
    let mut scene = Scene::open(cx, dialog(extra));
    scene.wait(0.5);
    let panel = scene.at("panel");
    scene.click_at(panel.origin + point(px(5.), px(195.)));
    scene.wait(0.5);
    assert!(!scene.is_dismissed(), "a click inside is no click outside");
    scene.reports();
    scene.click_at(panel.origin - point(px(5.), px(5.)));
    scene.wait(0.5);
    assert!(scene.is_dismissed());
    let reports = scene.reports();
    assert_eq!(reports[0][1]["resolution"]["type"], "user_dismissed");
}

#[gpui::test]
fn a_press_that_starts_inside_does_not_close_it(cx: &mut TestAppContext) {
    let extra = json!({ "dismiss_on_touch_outside": true });
    let mut scene = Scene::open(cx, dialog(extra));
    scene.wait(0.5);
    let panel = scene.at("panel");
    scene.drag(
        panel.bottom_right() - point(px(5.), px(5.)),
        point(px(50.), px(50.)),
    );
    scene.wait(0.5);
    assert!(!scene.is_dismissed());
}

#[gpui::test]
fn no_layout_leaves_its_shade_over_the_app(cx: &mut TestAppContext) {
    for duration in [86_400_000_u64, u64::MAX] {
        let effect = json!({ "type": "fade", "duration_milliseconds": duration });
        let placement = json!({
            "size": { "width": 300, "height": 200 }, "shade_color": hex("#000000"),
            "transition": { "in": effect, "out": effect },
        });
        let close = button("no", json!({ "button_click": ["dismiss"] }));
        let view = modal(placement, json!({}), column(vec![close]));
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, layout(&view));
        scene.wait(0.5);
        scene.click("no");
        scene.wait(61.);
        assert!(scene.is_dismissed(), "{duration}");
        scene.click("host");
        assert_eq!(scene.page.read_with(scene.cx, |page, _| page.clicks), 1);
    }
}

#[gpui::test]
fn it_takes_as_long_to_go_as_the_layout_says(cx: &mut TestAppContext) {
    for seconds in [0.5, 3., 5., 60.] {
        let effect = json!({ "type": "fade", "duration_milliseconds": seconds * 1000. });
        let placement = json!({
            "size": { "width": 300, "height": 200 }, "transition": { "out": effect },
        });
        let close = button("no", json!({ "button_click": ["dismiss"] }));
        let view = modal(placement, json!({}), column(vec![close]));
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, layout(&view));
        scene.wait(0.5);
        scene.click("no");
        scene.wait(seconds - 0.1);
        assert!(!scene.is_dismissed(), "before {seconds} s");
        scene.wait(0.2);
        assert!(scene.is_dismissed(), "after {seconds} s");
    }
}

#[gpui::test]
fn it_is_never_larger_than_the_window(cx: &mut TestAppContext) {
    let placement = json!({
        "size": { "width": 400, "height": 500, "min_width": 400, "min_height": 500 },
        "margin": { "top": 10, "bottom": 10, "start": 10, "end": 10 },
    });
    let close = button("no", json!({ "button_click": ["dismiss"] }));
    let items = vec![
        sized(json!("100%"), json!(30), close),
        sized(json!("100%"), json!("100%"), empty("#FFFFFF")),
    ];
    let view = modal(placement, json!({}), list("vertical", items));
    let mut scene = Scene::open(cx, layout(&view));
    scene.resize_window(1000., 800.);
    assert_eq!(scene.at("panel").size, size(px(400.), px(500.)));
    scene.resize_window(200., 150.);
    let panel = scene.at("panel");
    assert_eq!(panel.origin, point(px(10.), px(10.)));
    assert_eq!(panel.size, size(px(180.), px(130.)));
    scene.click("no");
    scene.wait(0.5);
    assert!(scene.is_dismissed());
}

/// A window that changes its size meanwhile must not keep the scene busy.
#[gpui::test]
fn a_scene_that_leaves_measures_nothing(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(label("Hello")));
    scene.wait(0.5);
    let view = scene.view.clone();
    view.update_in(scene.cx, |view, window, cx| {
        view.dismiss(Resolution::UserDismissed, window, cx);
    });
    scene.cx.run_until_parked();
    scene.redraws();
    scene.resize_window(500., 300.);
    // The window draws once at its new size.
    assert_eq!(scene.redraws(), 1);
    scene.wait(0.5);
    assert!(scene.is_dismissed());
}

#[gpui::test]
fn the_window_picks_the_placement(cx: &mut TestAppContext) {
    let place = |width: Value, vertical: &str| {
        json!({
            "size": { "width": width, "height": 100, "max_width": 600 },
            "position": { "horizontal": "end", "vertical": vertical },
            "margin": { "top": 20, "end": 30 },
        })
    };
    let selectors = json!({ "placement_selectors": [
        { "window_size": "small", "placement": place(json!("100%"), "bottom") },
        { "orientation": "portrait", "placement": place(json!("50%"), "center") },
    ] });
    let view = modal(place(json!(200), "top"), selectors, empty("#FFFFFF"));
    let mut scene = Scene::open(cx, layout(&view));

    scene.resize_window(1400., 900.);
    assert_eq!(scene.at("panel").size, size(px(200.), px(100.)));
    assert_eq!(scene.at("panel").top_right(), point(px(1370.), px(20.)));

    scene.resize_window(500., 800.);
    let panel = scene.at("panel");
    assert_eq!(panel.size.width, px(470.), "100% of what the margins leave");
    assert_eq!(panel.bottom_right(), point(px(470.), px(800.)));

    scene.resize_window(1100., 1300.);
    let panel = scene.at("panel");
    assert_eq!(
        panel.size.width,
        px(520.),
        "half the window with its margin"
    );
    assert_eq!(panel.right(), px(1070.));
    assert_eq!(panel.top(), px(610.), "in the middle below the margin");
}

/// A part of the window is what the panel takes of it with its margin, as a
/// part of a container is what an item takes of it with its margin.
#[gpui::test]
fn the_margin_comes_out_of_a_part_of_the_window(cx: &mut TestAppContext) {
    let sizes = [
        json!({ "width": "50%", "height": "25%" }),
        json!({ "width": "100%", "height": 100, "max_width": "50%", "min_height": "25%" }),
    ];
    for stated in sizes {
        let placement = json!({
            "size": stated, "margin": { "top": 20, "bottom": 40, "start": 10, "end": 30 },
        });
        let view = modal(placement, json!({}), empty("#FFFFFF"));
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, layout(&view));
        scene.resize_window(1000., 800.);
        let panel = scene.at("panel");
        assert_eq!(panel.size, size(px(460.), px(140.)), "{stated}");
        assert_eq!(
            panel.origin,
            point(px(260.), px(320.)),
            "in the middle of what the margin leaves"
        );
    }
}

#[gpui::test]
fn content_keeps_clear_of_round_corners(cx: &mut TestAppContext) {
    let part = |name: &str, margin: Value| {
        let look = json!({ "identifier": name, "background_color": hex("#FF0000") });
        let view = merged(list("vertical", vec![]), look);
        merged(
            sized(json!("100%"), json!(40), view),
            json!({ "margin": margin }),
        )
    };
    let parts = vec![
        part("photo", json!({})),
        part("middle", json!({})),
        part("aside", json!({ "start": 10 })),
    ];
    let view = json!({ "type": "container", "items": [{
        "position": { "horizontal": "center", "vertical": "top" },
        "size": { "width": "100%", "height": "auto" },
        "view": list("vertical", parts),
    }] });
    let placement = json!({
        "size": { "width": 300, "height": "auto" }, "border": { "radius": 20 },
        "background_color": hex("#FFFFFF"),
    });
    let mut scene = Scene::open(cx, layout(&modal(placement, json!({}), view)));
    scene.wait(0.5);
    let panel = scene.at("panel");
    assert_eq!(panel.size, size(px(300.), px(120.)));
    let red = Background::from(gpui::rgb(0xFF0000));
    let mut is_red = |x: f32, y: f32| {
        let at = panel.origin + point(px(x), px(y));
        scene.fill_at(at) == Some(red)
    };
    // The arc of a corner of 20 points passes 5.9 points from it.
    assert!(
        is_red(8., 8.) && is_red(292., 8.),
        "the photo fills the top"
    );
    assert!(!is_red(2., 2.) && !is_red(298., 2.), "inside the corners");
    assert!(is_red(1., 41.) && is_red(299., 79.), "the middle is square");
    assert!(is_red(292., 112.) && !is_red(298., 118.));
    assert!(is_red(11., 81.), "the aside starts 10 points in");
    assert!(
        is_red(14., 114.) && !is_red(11., 119.),
        "and ends at the arc"
    );
}

#[gpui::test]
fn a_press_beside_the_controls_of_a_dialog_takes_the_focus(cx: &mut TestAppContext) {
    let view = column(vec![button("one", json!({})), button("two", json!({}))]);
    let placement = json!({ "size": { "width": 300, "height": 200 } });
    let mut scene = Scene::settled(cx, layout(&modal(placement, json!({}), view)));
    let beside = scene.at("panel").bottom_right() - point(px(20.), px(20.));
    scene.click("two");
    assert_eq!(scene.stop(), "two label");
    scene.click_at(beside);
    assert_eq!(scene.stop(), "scene");
    scene.press("enter");
    assert_eq!(scene.lines_around("two"), []);
    scene.press("tab");
    assert_eq!(scene.stop(), "one label");
}

#[gpui::test]
fn a_press_on_the_shade_leaves_the_focus_where_it_is(cx: &mut TestAppContext) {
    let buttons = ["one", "two", "three"].map(|name| button(name, json!({})));
    let placement = json!({ "size": { "width": 300, "height": 200 } });
    let view = column(buttons.to_vec());
    let mut scene = Scene::settled(cx, layout(&modal(placement, json!({}), view)));
    scene.press("tab");
    assert_eq!(scene.stop(), "two label");
    let ring = scene.lines_around("two");
    assert_ne!(ring, []);
    scene.click_at(point(px(5.), px(5.)));
    assert_eq!(scene.stop(), "two label");
    assert_eq!(scene.lines_around("two"), ring);
    scene.press("tab");
    assert_eq!(scene.stop(), "three label");
}

/// GPUI puts a panel on a whole pixel. The rows in it are counted from where it exactly is.
#[gpui::test]
fn the_rows_of_a_modal_begin_at_the_nearest_pixel(cx: &mut TestAppContext) {
    for (edge, part) in [("top", 0.), ("center", 0.5), ("bottom", 1.)] {
        for border in [0., 4.] {
            let placement = json!({
                "size": { "width": 300, "height": "auto" },
                "position": { "horizontal": "center", "vertical": edge },
                "margin": { "top": 8, "bottom": 16 },
                "border": { "stroke_width": border, "stroke_color": hex("#000000") },
            });
            let scene = layout(&modal(placement, json!({}), uneven_rows()));
            let mut scene = Scene::settled(cx, scene);
            let window = scene.cx.update(|window, _| window.viewport_size());
            let free = f32::from(window.height) - 24. - 70.6 - 2. * border;
            scene.assert_rows_from(None, 8. + free * part + border);
        }
    }
}

/// GPUI rounds each length of a style. These are parts of the window instead.
#[gpui::test]
fn the_limits_and_margins_of_a_modal_are_exact(cx: &mut TestAppContext) {
    let low = || uneven_rows();
    let high = || {
        let mut rows = uneven_rows();
        let more = sized(json!("100%"), json!(900), empty("#FFFFFF"));
        rows["items"].as_array_mut().unwrap().push(more);
        json!({ "type": "scroll_layout", "direction": "vertical", "view": rows })
    };
    let whole = [0., 0.];
    let cases = [
        (json!({ "min_height": 257 }), 257., whole, low()),
        (json!({ "min_height": "43.3%" }), 277.12, whole, low()),
        (json!({ "max_height": 257.4 }), 257.4, whole, high()),
        (json!({ "max_height": "43.3%" }), 277.12, whole, high()),
        (json!({}), 70.6, [7.5, 3.3], low()),
        (json!({ "min_height": "100%" }), 624.3, [12.4, 3.3], low()),
    ];
    for (limits, height, [top, bottom], view) in cases {
        let size = merged(json!({ "width": 300, "height": "auto" }), limits.clone());
        let margin = json!({ "top": top, "bottom": bottom });
        let placement = json!({ "size": size, "margin": margin });
        let mut scene = Scene::settled(cx, layout(&modal(placement, json!({}), view)));
        scene.resize_window(480., 640.);
        scene.wait(0.5);
        scene.assert_rows_from(None, top + (640. - top - bottom - height) / 2.);
    }
}

#[gpui::test]
fn a_part_of_the_window_is_exact_in_a_modal(cx: &mut TestAppContext) {
    let placement = json!({ "size": { "width": "33.3%", "height": "50%" } });
    let half = |color| sized(json!("50%"), json!("100%"), empty(color));
    let halves = list("horizontal", vec![half("#FF0000"), half("#00FF00")]);
    let mut scene = Scene::settled(cx, layout(&modal(placement, json!({}), halves)));
    scene.resize_window(481., 640.);
    scene.wait(0.5);
    scene.cx.update(|window, _| {
        window.set_scale_factor(1.);
        window.refresh();
    });
    // 160.173 wide, from 160.41 to 320.59 with the middle at 240.5.
    let red = scene.boxes("shade", 0xff0000)[0];
    assert_eq!([red[0], red[2]], [160., 81.]);
}

/// Its rows are higher than the window by less than a pixel, and do not move for that.
#[gpui::test]
fn a_modal_that_is_a_bit_too_high_begins_at_the_top(cx: &mut TestAppContext) {
    let placement = json!({ "size": { "width": 300, "height": "auto" } });
    let mut scene = Scene::settled(cx, layout(&modal(placement, json!({}), uneven_rows())));
    scene.resize_window(480., 70.);
    scene.wait(0.5);
    scene.cx.update(|window, _| {
        window.set_scale_factor(1.);
        window.refresh();
    });
    // The first row ends at 20.4, not at 20.1, and the second one at 50.6.
    let green = scene.boxes("shade", 0x00ff00)[0];
    assert_eq!([green[1], green[3]], [20., 31.]);
}
