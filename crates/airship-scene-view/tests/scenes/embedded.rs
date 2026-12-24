//! An embedded scene is a part of the page of the host.

use gpui::{TestAppContext, px, size};
use serde_json::json;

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
