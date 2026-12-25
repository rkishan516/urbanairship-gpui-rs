//! An embedded scene is a part of the page of the host.

use gpui::{TestAppContext, px, size};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

#[gpui::test]
fn the_host_sizes_it(cx: &mut TestAppContext) {
    let view = embedded(
        json!({ "width": "100%", "height": "50%" }),
        list(
            "vertical",
            vec![sized(json!("50%"), json!(40), button("ok", json!({})))],
        ),
    );
    let mut scene = Scene::open(cx, layout(&view));
    let slot = scene.at("slot");
    let panel = scene.at("panel");
    assert_eq!(panel.size, size(px(600.), px(200.)));
    assert_eq!(panel.center(), slot.center());
    assert_eq!(scene.at("ok").size, size(px(300.), px(40.)));

    scene.resize_slot(200., 100.);
    assert_eq!(scene.at("panel").size, size(px(200.), px(50.)));
    assert_eq!(scene.at("ok").size.width, px(100.));
}

#[gpui::test]
fn it_can_be_as_high_as_its_content(cx: &mut TestAppContext) {
    let view = embedded(
        json!({ "width": "100%", "height": "auto" }),
        list(
            "vertical",
            vec![sized(json!("100%"), json!(70), empty("#FFFFFF"))],
        ),
    );
    let mut scene = Scene::open(cx, layout(&view));
    let panel = scene.at("panel");
    assert_eq!(panel.size, size(px(600.), px(70.)));
    assert_eq!(panel.top(), scene.at("slot").top());
}

#[gpui::test]
fn it_can_bring_its_own_size(cx: &mut TestAppContext) {
    let view = embedded(json!({ "width": 300, "height": 120 }), empty("#FFFFFF"));
    let mut scene = Scene::open(cx, layout(&view));
    let panel = scene.at("panel");
    assert_eq!(panel.size, size(px(300.), px(120.)));
    assert_eq!(panel.top(), scene.at("slot").top());
}

#[gpui::test]
fn a_margin_keeps_it_away_from_the_edges_of_its_place(cx: &mut TestAppContext) {
    let all = json!({ "width": "100%", "height": "100%" });
    let mut view = embedded(all, empty("#FFFFFF"));
    view["presentation"]["default_placement"]["margin"] =
        json!({ "top": 10, "bottom": 20, "start": 30, "end": 40 });
    let mut scene = Scene::open(cx, layout(&view));
    let (slot, panel) = (scene.at("slot"), scene.at("panel"));
    assert_eq!(panel.top() - slot.top(), px(10.));
    assert_eq!(slot.bottom() - panel.bottom(), px(20.));
    assert_eq!(panel.left() - slot.left(), px(30.));
    assert_eq!(slot.right() - panel.right(), px(40.));
}

#[gpui::test]
fn it_says_whether_its_height_is_a_share_of_its_place(cx: &mut TestAppContext) {
    let mut takes_height = |presentation: Value| {
        let scene = Scene::open(cx, layout(&presentation));
        (scene.view).read_with(scene.cx, |view, _| view.takes_height_from_host())
    };
    let embedded =
        |height: Value| embedded(json!({ "width": "100%", "height": height }), label("hi"));
    assert!(takes_height(embedded(json!("50%"))));
    assert!(!takes_height(embedded(json!("auto"))));
    assert!(!takes_height(embedded(json!(120))));
    let half = json!({ "size": { "width": "50%", "height": "50%" } });
    assert!(!takes_height(modal(half, json!({}), label("hi"))));
}

#[gpui::test]
fn the_app_around_it_goes_on(cx: &mut TestAppContext) {
    let view = embedded(
        json!({ "width": "100%", "height": "100%" }),
        column(vec![button("ok", json!({}))]),
    );
    let mut scene = Scene::open(cx, layout(&view));
    scene.click("host");
    scene.press("tab enter");
    let taps = scene.reports();
    assert_eq!(taps.last().unwrap()[0], "in_app_button_tap");
    scene.press("escape");
    assert!(!scene.is_dismissed());
    scene.press("tab enter");
    assert_eq!(scene.page.read_with(scene.cx, |page, _| page.clicks), 2);
}

#[gpui::test]
fn a_dismissed_scene_leaves_its_place(cx: &mut TestAppContext) {
    let view = embedded(
        json!({ "width": "100%", "height": "100%" }),
        column(vec![button(
            "close",
            json!({ "button_click": ["dismiss"] }),
        )]),
    );
    let mut scene = Scene::open(cx, layout(&view));
    scene.click("close");
    scene.wait(0.5);
    assert!(scene.is_dismissed());
    assert!(!scene.has("panel"));
}

#[gpui::test]
fn a_change_of_theme_reaches_what_shows(cx: &mut TestAppContext) {
    let visible = json!({ "type": "empty_view" });
    let mut view = embedded(json!({ "width": "100%", "height": "100%" }), visible);
    view["view"]["background_color"] = json!({
        "default": { "hex": "#FFFFFF", "alpha": 1 },
        "selectors": [{ "dark_mode": true, "color": { "hex": "#101010", "alpha": 1 } }],
    });
    let mut scene = Scene::open(cx, layout(&view));
    let view = scene.view.clone();
    let color = scene.background_of("view");
    view.update_in(scene.cx, |view, window, cx| {
        let mut environment = view.state().environment().clone();
        environment.dark_mode = true;
        view.set_environment(environment, window, cx);
    });
    scene.cx.run_until_parked();
    let light = gpui::Background::from(gpui::rgb(0xFFFFFF));
    assert_eq!(color, Some(light));
    let dark = gpui::Background::from(gpui::rgb(0x101010));
    assert_eq!(scene.background_of("view"), Some(dark));
}
