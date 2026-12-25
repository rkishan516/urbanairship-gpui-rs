//! What a web page would decide with its stylesheet.

use airship_scene_view::{FocusRing, HostStyle};
use gpui::{TestAppContext, px, rgb};
use serde_json::{Value, json};

use crate::sample::{button, column, form, hex, label, list, merged, sized};
use crate::support::{BROWSER_RING, Scene, full};

#[gpui::test]
fn the_app_is_asked_for_its_style_once_per_draw(cx: &mut TestAppContext) {
    let view = column(vec![label("One"), label("Two")]);
    let scene = Scene::settled(cx, full(view));
    scene.host.style_questions.take();
    scene.view.update(scene.cx, |_, cx| cx.notify());
    scene.cx.run_until_parked();
    assert_eq!(scene.host.style_questions.take(), 1);
}

/// One of each kind of button and choice, by name.
fn controls() -> (Vec<&'static str>, Value) {
    let hello = || label("Hello");
    let icon = json!({ "type": "icon", "icon": "close", "color": hex("#000000") });
    let layers = json!([{
        "type": "shape", "shape": { "type": "ellipse", "color": hex("#FF0000") },
    }]);
    let controls = [
        json!({ "type": "image_button", "identifier": "image", "image": icon }),
        json!({ "type": "stack_image_button", "identifier": "stack", "items": layers }),
        json!({ "type": "button_layout", "identifier": "layout", "view": hello() }),
        json!({ "type": "basic_toggle_layout", "identifier": "toggle", "view": hello() }),
        button("label", json!({})),
        json!({ "type": "toggle", "identifier": "switch", "style": switch() }),
    ];
    let names = vec!["image", "stack", "layout", "toggle", "label", "switch"];
    // GPUI paints a line with square corners as four boxes.
    let round = json!({ "border": { "radius": 4 } });
    let rows = controls.map(|view| sized(json!(100), json!(40), merged(view, round.clone())));
    (names, form(vec![list("vertical", rows.into())]))
}

fn switch() -> Value {
    json!({ "type": "switch", "toggle_colors": { "on": hex("#00AA00"), "off": hex("#999999") } })
}

#[gpui::test]
fn the_ring_of_the_app_is_only_for_what_a_page_has_as_a_button(cx: &mut TestAppContext) {
    let (names, view) = controls();
    let mut scene = Scene::settled(cx, full(view));
    let ring = FocusRing::Solid {
        width: px(2.),
        color: rgb(0xcc2200).into(),
        offset: px(1.),
    };
    scene.host.host_style.set(HostStyle {
        button_focus_ring: ring,
        ..HostStyle::default()
    });
    for name in names {
        scene.press("tab");
        let is_plain = ["label", "switch"].contains(&name);
        let expected = if is_plain {
            BROWSER_RING.to_vec()
        } else {
            vec![(0xcc2200, 2., 3.)]
        };
        assert_eq!(scene.lines_around(name), expected, "{name}");
    }
}

#[gpui::test]
fn a_new_ring_shows_when_the_window_is_drawn_again(cx: &mut TestAppContext) {
    let view = json!({ "type": "button_layout", "identifier": "layout", "view": label("Hello") });
    let mut scene = Scene::settled(cx, full(column(vec![view])));
    scene.press("tab");
    assert_eq!(scene.lines_around("layout"), BROWSER_RING);
    scene.host.host_style.set(HostStyle {
        button_focus_ring: FocusRing::None,
        ..HostStyle::default()
    });
    scene.cx.update(|_, cx| cx.refresh_windows());
    scene.cx.run_until_parked();
    assert_eq!(scene.lines_around("layout"), []);
}
