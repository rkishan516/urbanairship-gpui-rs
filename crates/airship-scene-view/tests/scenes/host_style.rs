//! What a web page would decide with its stylesheet.

use std::rc::Rc;

use airship_layout::model::AirshipLayout;
use airship_scene_view::{FocusRing, HostStyle, SceneOptions, SceneView};
use airship_ui::Scheme;
use gpui::{Background, TestAppContext, VisualTestContext, Window, px, rgb};
use serde_json::{Value, json};

use crate::sample::{button, column, embedded, form, hex, label, list, merged, sized};
use crate::support::{BROWSER_RING, Host, Scene, full, layout};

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
    // The first one has the focus from the start, without a ring until a key is pressed.
    scene.press("shift-tab");
    for name in names {
        scene.press("tab");
        if name == "toggle" {
            // It takes no corners from the layout, so its ring is painted as boxes.
            assert!(!scene.boxes(name, 0xcc2200).is_empty());
            continue;
        }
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

/// White in a light scene, and nearly black in a dark one.
fn page_of_the_scheme() -> AirshipLayout {
    let view = json!({ "type": "empty_view", "background_color": {
        "default": { "hex": "#FFFFFF", "alpha": 1 },
        "selectors": [{ "dark_mode": true, "color": { "hex": "#101010", "alpha": 1 } }],
    } });
    layout(&embedded(
        json!({ "width": "100%", "height": "100%" }),
        view,
    ))
}

fn is_dark(cx: &mut VisualTestContext) -> bool {
    let shows = |window: &mut Window, color| {
        let color = Background::from(rgb(color));
        let mut quads = window.painted_quads().into_iter();
        quads.any(|quad| quad.background == color)
    };
    let (light, dark) = cx.update(|window, _| (shows(window, 0xffffff), shows(window, 0x101010)));
    assert_ne!(light, dark);
    dark
}

/// A window says how it looks once more right after it opened, here that it is light.
#[gpui::test]
fn a_scene_keeps_its_colours_when_the_window_changes(cx: &mut TestAppContext) {
    cx.update(airship_scene_view::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let mut options = SceneOptions::new("seed", window);
        options.environment.dark_mode = true;
        let layout = page_of_the_scheme().into();
        SceneView::new(layout, options, Rc::new(Host::default()), window, cx)
    });
    cx.run_until_parked();
    assert!(is_dark(cx));
}

#[gpui::test]
fn the_scheme_of_the_app_counts_when_a_scene_opens(cx: &mut TestAppContext) {
    let style = |scheme| HostStyle {
        scheme,
        ..HostStyle::default()
    };
    let host = Host::default();
    host.host_style.set(style(Some(Scheme::Dark)));
    let scene = Scene::with(cx, page_of_the_scheme(), host, |_| ());
    assert!(is_dark(scene.cx));

    scene.host.host_style.set(style(Some(Scheme::Light)));
    scene.cx.update(|_, cx| cx.refresh_windows());
    scene.cx.run_until_parked();
    assert!(is_dark(scene.cx));

    let host = Host::default();
    host.host_style.set(style(Some(Scheme::Light)));
    let in_the_dark = |options: &mut SceneOptions| options.environment.dark_mode = true;
    let next = Scene::with(cx, page_of_the_scheme(), host, in_the_dark);
    assert!(!is_dark(next.cx));
}
