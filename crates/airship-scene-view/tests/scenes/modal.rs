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
    scene.press("tab tab");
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
        scene.wait(5.);
        assert!(scene.is_dismissed(), "{duration}");
        scene.click("host");
        assert_eq!(scene.page.read_with(scene.cx, |page, _| page.clicks), 1);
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

/// Comes and goes within two seconds.
fn moving(motion: Value) -> AirshipLayout {
    let effect = merged(motion, json!({ "duration_milliseconds": 2000 }));
    let placement = json!({
        "size": { "width": 300, "height": 200 }, "shade_color": hex("#000000"),
        "background_color": hex("#FFFFFF"), "transition": { "in": effect, "out": effect },
    });
    let close = button("no", json!({ "button_click": ["dismiss"] }));
    layout(&modal(placement, json!({}), column(vec![close])))
}

fn is_partly_there(fill: Option<Background>, settled: u32) -> bool {
    let fill = fill.unwrap();
    fill != Background::from(gpui::rgb(settled)) && !fill.is_transparent()
}

/// The shade does not move with the panel, and it does not show at once either.
#[gpui::test]
fn the_shade_fades_while_the_panel_slides(cx: &mut TestAppContext) {
    let edge = json!({ "horizontal": "center", "vertical": "bottom" });
    let mut scene = Scene::open(cx, moving(json!({ "type": "slide", "edge": edge })));
    scene.resize_window(1000., 800.);
    let black = Background::from(gpui::rgb(0x000000));
    let white = Background::from(gpui::rgb(0xFFFFFF));

    scene.wait(0.5);
    assert!(is_partly_there(scene.background_of("shade"), 0x000000));
    assert_eq!(scene.background_of("panel"), Some(white), "all there");
    let panel = scene.at("panel");
    assert!(panel.top() > px(300.), "and below its place: {panel:?}");

    scene.wait(2.);
    assert_eq!(scene.background_of("shade"), Some(black));
    assert_eq!(scene.at("panel").origin, point(px(350.), px(300.)));

    scene.click("no");
    scene.wait(0.5);
    assert!(
        is_partly_there(scene.background_of("shade"), 0x000000),
        "it goes as it came"
    );
    assert_eq!(scene.background_of("panel"), Some(white));
    assert!(scene.at("panel").top() > px(300.));
}

#[gpui::test]
fn a_panel_that_fades_stays_in_its_place(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, moving(json!({ "type": "fade" })));
    scene.resize_window(1000., 800.);
    scene.wait(0.5);
    assert!(is_partly_there(scene.background_of("shade"), 0x000000));
    assert!(is_partly_there(scene.background_of("panel"), 0xFFFFFF));
    assert_eq!(scene.at("panel").origin, point(px(350.), px(300.)));
}
