//! A modal has the window for itself until it is closed.

use airship_layout::model::AirshipLayout;
use gpui::{TestAppContext, point, px, size};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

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
    let reports = scene.reports();
    assert_eq!(reports[0][1]["resolution"]["type"], "user_dismissed");
    scene.wait(0.5);
    assert!(scene.is_dismissed());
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
    assert_eq!(panel.size.width, px(535.));
    assert_eq!(panel.right(), px(1070.));
    assert_eq!(panel.top(), px(610.), "in the middle below the margin");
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
    let mut corners = |name| {
        let radii = scene.quad_of(name).unwrap().corner_radii;
        [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ]
        .map(|radius| radius.as_f32() > 0.)
    };
    assert_eq!(corners("photo"), [true, true, false, false]);
    assert_eq!(corners("middle"), [false; 4]);
    assert_eq!(corners("aside"), [false, false, true, false]);
}
