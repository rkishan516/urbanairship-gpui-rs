//! An embedded scene is a part of the page of the host.

use gpui::{TestAppContext, point, px, size};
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
    assert_eq!(panel.center(), scene.at("slot").center());
}

#[gpui::test]
fn it_can_bring_its_own_size(cx: &mut TestAppContext) {
    let view = embedded(json!({ "width": 300, "height": 120 }), empty("#FFFFFF"));
    let mut scene = Scene::open(cx, layout(&view));
    let panel = scene.at("panel");
    assert_eq!(panel.size, size(px(300.), px(120.)));
    assert_eq!(panel.center(), scene.at("slot").center());
}

/// The height of the content in the tables below.
const CONTENT: f64 = 27.2;

/// `[left, top, width, height]` of the scene in a slot that is 300 wide, and the height that the
/// slot has then. `margin` is `[top, bottom, start, end]`.
fn place(
    cx: &mut TestAppContext,
    slot_height: Option<f32>,
    [width, height]: [Value; 2],
    [top, bottom, start, end]: [u32; 4],
) -> ([f32; 4], f32) {
    let content = sized(json!("100%"), json!(CONTENT), empty("#FFFFFF"));
    let sizes = json!({ "width": width, "height": height });
    let mut view = embedded(sizes, list("vertical", vec![content]));
    view["presentation"]["default_placement"]["margin"] =
        json!({ "top": top, "bottom": bottom, "start": start, "end": end });
    let mut scene = Scene::open(cx, layout(&view));
    match slot_height {
        Some(height) => scene.resize_slot(300., height),
        None => scene.hug_height(300.),
    }
    let (slot, panel) = (scene.at("slot"), scene.at("panel"));
    let from = panel.origin - slot.origin;
    let panel = [from.x, from.y, panel.size.width, panel.size.height];
    (panel.map(f32::from), slot.size.height.into())
}

/// Frames are drawn in whole pixels of the screen.
fn is_near(one: f32, other: f32) -> bool {
    (one - other).abs() <= 0.51
}

const ALL_20: [u32; 4] = [20; 4];
const TOP_40: [u32; 4] = [40, 0, 0, 0];
const START_60: [u32; 4] = [0, 0, 60, 0];
const NONE: [u32; 4] = [0; 4];

/// Measured in the Web SDK, but for a width in pixels that is more than the slot has. There the
/// Web SDK cuts the scene off at the end, and here it is as wide as its margins allow.
#[gpui::test]
fn it_sits_in_a_slot_with_a_height_as_on_the_web(cx: &mut TestAppContext) {
    let rows = [
        (200., "100%", json!("100%"), NONE, [0., 0., 300., 200.]),
        (200., "100%", json!("100%"), ALL_20, [20., 0., 260., 200.]),
        (200., "100%", json!("100%"), TOP_40, [0., 20., 300., 200.]),
        (200., "80%", json!("80%"), ALL_20, [30., 20., 240., 160.]),
        (200., "90%", json!("90%"), ALL_20, [20., 10., 260., 180.]),
        (200., "100%", json!("80%"), TOP_40, [0., 40., 300., 160.]),
        (200., "100%", json!("50%"), TOP_40, [0., 70., 300., 100.]),
        (200., "100%", json!("120%"), NONE, [0., -20., 300., 240.]),
        (200., "100%", json!(100), NONE, [0., 50., 300., 100.]),
        (200., "100%", json!(100), ALL_20, [20., 50., 260., 100.]),
        (200., "100%", json!(100), TOP_40, [0., 70., 300., 100.]),
        (200., "100%", json!(400), NONE, [0., 0., 300., 400.]),
        (200., "100%", json!(400), ALL_20, [20., 20., 260., 400.]),
        (200., "100%", json!("auto"), NONE, [0., 86.4, 300., 27.2]),
        (200., "100%", json!("auto"), TOP_40, [0., 106.4, 300., 27.2]),
        (200., "150", json!(50), NONE, [75., 75., 150., 50.]),
        (200., "500", json!(100), NONE, [0., 50., 300., 100.]),
        (200., "500", json!(100), ALL_20, [20., 50., 260., 100.]),
        (20., "100%", json!("auto"), NONE, [0., 0., 300., 27.2]),
        (20., "100%", json!("100%"), NONE, [0., 0., 300., 20.]),
    ];
    for (slot_height, width, height, margin, expected) in rows {
        let row = format!("{width} x {height}, margin {margin:?}, in {slot_height}");
        let size = [dimension(width), height];
        let (panel, slot) = place(cx, Some(slot_height), size, margin);
        let is_right = panel.iter().zip(expected).all(|(it, at)| is_near(*it, at));
        assert!(is_right, "{row}: {panel:?} instead of {expected:?}");
        assert!(is_near(slot, slot_height), "{row}: the slot is {slot} high");
    }
}

/// The slot is as high as the scene with its margins, where a percentage counts as `auto`.
/// After that a percentage is a part of the slot.
#[gpui::test]
fn it_gives_a_slot_without_a_height_its_own_as_on_the_web(cx: &mut TestAppContext) {
    let rows = [
        ("100%", json!("100%"), NONE, 27.2, [0., 0., 300., 27.2]),
        ("100%", json!("50%"), NONE, 27.2, [0., 6.8, 300., 13.6]),
        ("100%", json!("100%"), ALL_20, 67.2, [20., 0., 260., 67.2]),
        ("100%", json!("50%"), ALL_20, 67.2, [20., 16.8, 260., 33.6]),
        ("100%", json!("auto"), TOP_40, 67.2, [0., 40., 300., 27.2]),
        ("100%", json!(100), ALL_20, 140., [20., 20., 260., 100.]),
        ("80%", json!(100), START_60, 100., [60., 0., 240., 100.]),
        ("50%", json!(100), START_60, 100., [105., 0., 150., 100.]),
        ("150", json!(100), START_60, 100., [105., 0., 150., 100.]),
        ("120%", json!(100), NONE, 100., [0., 0., 300., 100.]),
    ];
    for (width, height, margin, slot_height, expected) in rows {
        let row = format!("{width} x {height}, margin {margin:?}");
        let (panel, slot) = place(cx, None, [dimension(width), height], margin);
        let is_right = panel.iter().zip(expected).all(|(it, at)| is_near(*it, at));
        assert!(is_right, "{row}: {panel:?} instead of {expected:?}");
        assert!(is_near(slot, slot_height), "{row}: the slot is {slot} high");
    }
}

fn dimension(text: &str) -> Value {
    text.parse::<u32>()
        .map_or_else(|_| json!(text), Value::from)
}

#[gpui::test]
fn its_margins_count_when_it_is_centred(cx: &mut TestAppContext) {
    let all = json!({ "width": "100%", "height": "100%" });
    let mut view = embedded(all, empty("#FFFFFF"));
    view["presentation"]["default_placement"]["margin"] =
        json!({ "top": 10, "bottom": 20, "start": 30, "end": 40 });
    let mut scene = Scene::open(cx, layout(&view));
    let (slot, panel) = (scene.at("slot"), scene.at("panel"));
    assert_eq!(panel.size, size(px(530.), px(400.)));
    assert_eq!(panel.origin - slot.origin, point(px(30.), px(-5.)));
}

/// Without it, a story in a slot with a height would push its buttons out of the slot.
#[gpui::test]
fn a_share_of_the_slot_does_not_grow_with_the_content(cx: &mut TestAppContext) {
    let high = sized(json!("100%"), json!(900), empty("#FFFFFF"));
    let content = json!({
        "type": "scroll_layout", "direction": "vertical", "view": list("vertical", vec![high]),
    });
    let view = embedded(json!({ "width": "100%", "height": "100%" }), content);
    let mut scene = Scene::open(cx, layout(&view));
    assert_eq!(scene.at("panel"), scene.at("slot"));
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

/// The Web SDK shows and hides an embedded scene at once, whatever its `transition` says.
#[gpui::test]
fn it_comes_and_goes_without_motion(cx: &mut TestAppContext) {
    let edge = json!({ "horizontal": "start", "vertical": "top" });
    let effects = [
        json!({ "type": "fade", "duration_milliseconds": 1000 }),
        json!({ "type": "slide", "duration_milliseconds": 1000, "edge": edge }),
        json!({ "type": "explode", "duration_milliseconds": 1000, "corner": edge }),
    ];
    for effect in effects {
        let mut cx = cx.clone();
        let close = button("close", json!({ "button_click": ["dismiss"] }));
        let mut view = embedded(
            json!({ "width": "100%", "height": "100%" }),
            column(vec![close]),
        );
        let placement = &mut view["presentation"]["default_placement"];
        placement["background_color"] = hex("#FFFFFF");
        placement["transition"] = json!({ "in": effect, "out": effect });
        let mut scene = Scene::open(&mut cx, layout(&view));
        let white = gpui::Background::from(gpui::rgb(0xFFFFFF));
        assert_eq!(scene.background_of("panel"), Some(white), "{effect}");
        assert_eq!(scene.at("panel"), scene.at("slot"), "{effect}");

        scene.click("close");
        assert!(scene.is_dismissed(), "{effect}");
        assert!(!scene.has("panel"), "{effect}");
    }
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

/// GPUI puts a panel on a whole pixel. The rows in it are counted from where it exactly is.
#[gpui::test]
fn the_rows_of_an_embedded_scene_begin_at_the_nearest_pixel(cx: &mut TestAppContext) {
    for (height, top, bottom) in [(400., 0., 0.), (300., 0., 0.), (300., 16., 8.)] {
        let mut view = embedded(json!({ "width": "50%", "height": "auto" }), uneven_rows());
        view["presentation"]["default_placement"]["margin"] =
            json!({ "top": top, "bottom": bottom });
        let mut scene = Scene::settled(cx, layout(&view));
        scene.resize_slot(400., height);
        scene.cx.run_until_parked();
        let free = height - top - bottom - 70.6;
        scene.assert_rows_from(Some("slot"), top + free / 2.);
    }
}

/// A slot without a height is as high as the scene, which then begins where the slot does.
#[gpui::test]
fn the_rows_of_an_embedded_scene_begin_with_a_slot_as_high_as_they_are(cx: &mut TestAppContext) {
    let size = json!({ "width": "100%", "height": "auto" });
    let mut scene = Scene::settled(cx, layout(&embedded(size, uneven_rows())));
    scene.hug_height(300.);
    scene.assert_rows_from(Some("slot"), 0.);
}

/// The boxes of the app around the slot go to the pixel before, and the scene goes with them.
#[gpui::test]
fn an_embedded_scene_halfway_between_two_pixels_goes_up_with_its_rows(cx: &mut TestAppContext) {
    let row = |color| sized(json!("100%"), json!(20), empty(color));
    let rows = list("vertical", vec![row("#FF0000"), row("#00FF00")]);
    let size = json!({ "width": "100%", "height": "auto" });
    let mut scene = Scene::settled(cx, layout(&embedded(size, rows)));
    scene.resize_slot(300., 101.);
    scene.cx.update(|window, _| {
        window.set_scale_factor(1.);
        window.refresh();
    });
    scene.cx.run_until_parked();
    let rows = [0xff0000, 0x00ff00].map(|color| scene.boxes("slot", color)[0]);
    assert_eq!(rows, [[0., 30., 300., 20.], [0., 50., 300., 20.]]);
    assert_eq!(scene.at("panel").top() - scene.at("slot").top(), px(30.));
}
