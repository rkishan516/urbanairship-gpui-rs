//! A banner comes and goes without taking the window over.

use airship_layout::legacy::DisplayContent;
use airship_layout::model::AirshipLayout;
use airship_scene_view::SceneViewEvent;
use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, TestAppContext, point, px,
};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

fn greeting() -> Value {
    let line = sized(json!("100%"), json!("auto"), label("Hello"));
    list("vertical", vec![line])
}

fn top(extra: Value) -> AirshipLayout {
    let mut banner = banner("top", extra, greeting());
    banner["presentation"]["default_placement"]["background_color"] = hex("#FFFFFF");
    layout(&banner)
}

fn resolution(scene: &mut Scene<'_>) -> Option<Value> {
    let reports = scene.reports();
    let found = reports.iter().find(|it| it[0] == "in_app_resolution");
    found.map(|it| it[1]["resolution"].clone())
}

#[gpui::test]
fn a_banner_sits_at_its_edge(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, top(json!({})));
    let window = scene.cx.update(|window, _| window.viewport_size());
    scene.wait(0.5);
    let panel = scene.at("panel");
    assert_eq!(panel.top(), px(10.));
    assert_eq!(panel.size, gpui::size(px(400.), px(100.)));
    assert_eq!(panel.center().x, window.width / 2.);
}

#[gpui::test]
fn the_margin_comes_out_of_a_banners_part_of_the_window(cx: &mut TestAppContext) {
    let placement = json!({ "default_placement": {
        "size": { "width": "50%", "height": 100 },
        "position": { "horizontal": "center", "vertical": "top" },
        "margin": { "top": 10, "start": 20, "end": 40 },
    } });
    let view = banner("top", placement, greeting());
    let mut scene = Scene::open(cx, layout(&view));
    scene.resize_window(1000., 800.);
    scene.wait(0.5);
    let panel = scene.at("panel");
    assert_eq!(panel.size, gpui::size(px(440.), px(100.)));
    assert_eq!(panel.origin, point(px(270.), px(10.)));
}

/// As in a browser. Two pixels of the screen are one point here.
#[gpui::test]
fn a_banner_halfway_between_two_pixels_goes_right(cx: &mut TestAppContext) {
    let mut view = banner("top", json!({}), empty("#FF0000"));
    view["presentation"]["default_placement"]["size"]["width"] = json!(399.5);
    let mut scene = Scene::open(cx, layout(&view));
    scene.resize_window(1000., 800.);
    scene.wait(0.5);
    assert_eq!(scene.at("panel").origin, point(px(300.5), px(10.)));
}

/// GPUI puts a panel on a whole pixel. The rows in it are counted from where it exactly is.
#[gpui::test]
fn the_rows_of_a_banner_begin_at_the_nearest_pixel(cx: &mut TestAppContext) {
    for edge in ["top", "bottom"] {
        let mut view = banner(edge, json!({}), uneven_rows());
        let placement = &mut view["presentation"]["default_placement"];
        placement["size"]["height"] = json!("auto");
        placement["margin"] = json!({ "top": 8, "bottom": 8 });
        let mut scene = Scene::settled(cx, layout(&view));
        let window = scene.cx.update(|window, _| window.viewport_size());
        let top = match edge {
            "top" => 8.,
            _ => f32::from(window.height) - 8. - 70.6,
        };
        scene.assert_rows_from(None, top);
    }
}

#[gpui::test]
fn a_banner_leaves_after_its_time(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, top(json!({ "duration_seconds": 3 })));
    scene.wait(2.9);
    assert_eq!(resolution(&mut scene), None);
    scene.wait(0.3);
    assert_eq!(resolution(&mut scene), None, "it slides out first");
    assert!(!scene.is_dismissed());
    scene.wait(0.5);
    assert!(scene.is_dismissed());
    let expected = json!({ "type": "user_dismissed", "display_time": "3.300" });
    assert_eq!(resolution(&mut scene), Some(expected));
    assert!(!scene.has("panel"));
}

#[gpui::test]
fn a_banner_leaves_on_time_under_the_pointer(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, top(json!({ "duration_seconds": 3 })));
    scene.wait(1.);
    let middle = scene.at("panel").center();
    scene.hover(middle);
    scene.wait(1.);
    scene.start_drag(middle, point(px(0.), px(-3.)));
    scene.wait(1.5);
    assert!(scene.is_dismissed());
    let expected = json!({ "type": "user_dismissed", "display_time": "3.300" });
    assert_eq!(resolution(&mut scene), Some(expected));
}

#[gpui::test]
fn a_banner_leaves_on_time_with_the_keyboard_in_it(cx: &mut TestAppContext) {
    let extra = json!({ "duration_seconds": 3 });
    let view = column(vec![button("ok", json!({}))]);
    let mut scene = Scene::open(cx, layout(&banner("top", extra, view)));
    scene.press("tab");
    assert_eq!(scene.focused(), "ok label");
    scene.wait(3.5);
    assert!(scene.is_dismissed());
    assert_eq!(scene.focused(), "Host");
}

#[gpui::test]
fn a_banner_is_dragged_out(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, top(json!({})));
    scene.wait(0.5);
    let middle = scene.at("panel").center();

    scene.start_drag(middle, point(px(0.), px(-20.)));
    assert_eq!(scene.at("panel").top(), px(-10.), "it follows the pointer");
    scene.release(middle - point(px(0.), px(20.)));
    scene.wait(0.4);
    assert_eq!(scene.at("panel").top(), px(10.), "it springs back");

    scene.drag(middle, point(px(0.), px(70.)));
    scene.wait(0.4);
    assert_eq!(
        scene.at("panel").top(),
        px(10.),
        "only its own edge lets it out"
    );

    scene.drag(middle, point(px(0.), px(-60.)));
    scene.wait(0.5);
    assert!(scene.is_dismissed());
    let resolution = resolution(&mut scene).unwrap();
    assert_eq!(resolution["type"], "user_dismissed");
}

#[gpui::test]
fn a_banner_can_refuse_to_be_dragged(cx: &mut TestAppContext) {
    let mut banner = banner("bottom", json!({}), column(vec![label("Hello")]));
    banner["presentation"]["default_placement"]["swipe_to_dismiss"] = json!(false);
    let mut scene = Scene::open(cx, layout(&banner));
    scene.wait(0.5);
    let panel = scene.at("panel");
    let window = scene.cx.update(|window, _| window.viewport_size());
    assert_eq!(panel.bottom(), window.height - px(10.));
    scene.drag(panel.center(), point(px(0.), px(80.)));
    scene.wait(1.);
    assert_eq!(scene.at("panel"), panel);
}

#[gpui::test]
fn the_app_stays_usable_beside_a_banner(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, top(json!({})));
    scene.wait(0.5);
    scene.click("host");
    assert_eq!(scene.page.read_with(scene.cx, |page, _| page.clicks), 1);
    scene.press("escape");
    assert!(!scene.is_dismissed(), "the key was for the app");
}

pub fn message(extra: Value) -> AirshipLayout {
    let display = json!({
        "heading": { "text": "Sale" }, "body": { "text": "Today only" }, "placement": "top",
        "buttons": [{
            "id": "later", "label": { "text": "Later" }, "behavior": "cancel",
        }],
    });
    let content = DisplayContent::parse("banner", merged(display, extra)).unwrap();
    content.into_layout().unwrap()
}

#[gpui::test]
fn a_click_on_a_message_with_actions_runs_them(cx: &mut TestAppContext) {
    let actions = json!({ "open_url": "https://example.com" });
    let mut scene = Scene::open(cx, message(json!({ "actions": actions })));
    scene.wait(0.5);
    scene.take_events();
    scene.click("Sale");
    scene.wait(0.5);
    let events = scene.take_events();
    let ran = events
        .iter()
        .any(|it| matches!(it, SceneViewEvent::RunActions { .. }));
    assert!(ran, "{events:?}");
    assert!(matches!(
        events.last(),
        Some(SceneViewEvent::Dismissed { cancel: false })
    ));
}

#[gpui::test]
fn a_drag_on_a_message_is_no_click(cx: &mut TestAppContext) {
    let actions = json!({ "open_url": "https://example.com" });
    let mut scene = Scene::open(cx, message(json!({ "actions": actions })));
    scene.wait(0.5);
    scene.take_events();
    let at = scene.at("Sale").center();
    scene.drag(at, point(px(30.), px(0.)));
    scene.click("Later");
    scene.wait(0.5);
    let events = scene.take_events();
    let ran = events
        .iter()
        .any(|it| matches!(it, SceneViewEvent::RunActions { .. }));
    assert!(!ran, "{events:?}");
    assert!(matches!(
        events.last(),
        Some(SceneViewEvent::Dismissed { cancel: true })
    ));
}

#[gpui::test]
fn a_message_leaves_after_fifteen_seconds(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, message(json!({})));
    scene.wait(14.5);
    assert!(scene.has("Today only"));
    scene.wait(1.);
    assert!(scene.is_dismissed());
}

fn tappable(cx: &mut TestAppContext) -> Scene<'_> {
    let display = json!({
        "heading": { "text": "Sale" }, "placement": "top",
        "actions": { "open_url": "https://example.com" },
    });
    let content = DisplayContent::parse("banner", display).unwrap();
    let mut scene = Scene::open(cx, content.into_layout().unwrap());
    scene.wait(1.);
    scene
}

/// A busy window gets both halves of the click before it draws again.
#[gpui::test]
fn a_quick_click_on_a_banner_counts(cx: &mut TestAppContext) {
    let mut scene = tappable(cx);
    let position = scene.at("Sale").center();
    scene.hover(position);
    let (button, modifiers) = (MouseButton::Left, Modifiers::none());
    scene.cx.update(|window, cx| {
        let down = MouseDownEvent {
            position,
            modifiers,
            button,
            click_count: 1,
            first_mouse: false,
        };
        let up = MouseUpEvent {
            position,
            modifiers,
            button,
            click_count: 1,
        };
        window.dispatch_event(PlatformInput::MouseDown(down), cx);
        window.dispatch_event(PlatformInput::MouseUp(up), cx);
    });
    scene.wait(0.5);
    assert!(resolution(&mut scene).is_some());
}

/// The user went to another page of the app, where nothing has the keyboard yet.
#[gpui::test]
fn a_banner_that_never_had_the_keyboard_moves_none(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, top(json!({ "duration_seconds": 3 })));
    assert_eq!(scene.focused(), "Host");
    scene.page.update(scene.cx, |page, cx| {
        page.has_host = false;
        page.has_second_stop = true;
        cx.notify();
    });
    scene.cx.run_until_parked();
    assert_eq!(scene.focused(), "");
    scene.wait(4.);
    assert!(scene.is_dismissed());
    assert_eq!(scene.focused(), "", "the banner timed out by itself");
}
