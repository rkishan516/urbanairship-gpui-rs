//! How modals and banners come, stay and go, against what the Web SDK 2.25.2 was seen to do in Chromium.

use airship_layout::report::Resolution;
use gpui::{TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

/// What a CSS `ease-in` and `ease-out` have done after half of their time.
const EASE_IN_HALF: f32 = 0.3154;
const EASE_OUT_HALF: f32 = 0.6846;

fn dismissing(presentation: impl Fn(Value) -> Value) -> airship_layout::model::AirshipLayout {
    let close = button("no", json!({ "button_click": ["dismiss"] }));
    layout(&presentation(column(vec![close])))
}

/// 300 by 200 in the middle of a window of 1000 by 800.
fn moving_modal<'a>(cx: &'a mut TestAppContext, transition: &Value) -> Scene<'a> {
    let mut placement = json!({
        "size": { "width": 300, "height": 200 }, "shade_color": hex("#000000"),
        "background_color": hex("#FFFFFF"),
    });
    if !transition.is_null() {
        placement["transition"] = transition.clone();
    }
    let modal = dismissing(|view| modal(placement.clone(), json!({}), view));
    let mut scene = Scene::open(cx, modal);
    scene.resize_window(1000., 800.);
    scene
}

fn both(effect: Value) -> Value {
    json!({ "in": effect, "out": effect })
}

fn alpha(scene: &mut Scene<'_>, selector: &'static str) -> f32 {
    let fill = scene.background_of(selector);
    fill.and_then(|fill| fill.as_solid()).map_or(0., |it| it.a)
}

#[track_caller]
fn assert_near(is: f32, expected: f32, within: f32, what: &str) {
    assert!(
        (is - expected).abs() <= within,
        "{what}: {is}, not {expected}"
    );
}

/// How far the panel is from the middle of the window.
fn shift(scene: &mut Scene<'_>) -> [f32; 2] {
    let origin = scene.at("panel").origin;
    [f32::from(origin.x) - 350., f32::from(origin.y) - 300.]
}

struct Row {
    name: &'static str,
    transition: Value,
    /// Milliseconds of the way in and of the way out.
    lasts: [u64; 2],
    /// How far away the panel begins, and where it leaves to.
    away: [[f32; 2]; 2],
    /// Whether the panel has an opacity of its own on the way in and on the way out.
    fades: [bool; 2],
}

fn rows() -> Vec<Row> {
    let edge = |horizontal: &str, vertical: &str| {
        let edge = json!({ "horizontal": horizontal, "vertical": vertical });
        json!({ "type": "slide", "duration_milliseconds": 400, "edge": edge })
    };
    let corner = json!({ "horizontal": "end", "vertical": "bottom" });
    let row = |name, transition, lasts, away, fades| Row {
        name,
        transition,
        lasts,
        away: [away, away],
        fades: [fades, fades],
    };
    vec![
        row("absent", Value::Null, [200, 300], [0., 0.], true),
        row(
            "fade",
            both(json!({ "type": "fade" })),
            [200, 300],
            [0., 0.],
            true,
        ),
        row(
            "slide from the bottom",
            both(edge("center", "bottom")),
            [400, 400],
            [0., 800.],
            false,
        ),
        row(
            "slide from the start",
            both(edge("start", "center")),
            [400, 400],
            [-1000., 0.],
            false,
        ),
        row(
            "slide from a corner",
            both(edge("end", "top")),
            [400, 400],
            [1000., -800.],
            false,
        ),
        row(
            "slide from nowhere",
            both(edge("center", "center")),
            [400, 400],
            [0., 0.],
            false,
        ),
        row(
            "explode",
            both(json!({ "type": "explode", "duration_milliseconds": 400, "corner": corner })),
            [400, 400],
            [1000., 800.],
            false,
        ),
        Row {
            name: "only a way in",
            transition: json!({ "in": edge("center", "top") }),
            lasts: [400, 300],
            away: [[0., -800.], [0., 0.]],
            fades: [false, true],
        },
    ]
}

#[gpui::test]
fn a_modal_comes_and_goes_like_in_the_web_sdk(cx: &mut TestAppContext) {
    for row in rows() {
        let mut cx = cx.clone();
        let mut scene = moving_modal(&mut cx, &row.transition);
        let check = |scene: &mut Scene<'_>, way: usize, there: f32, when: &str| {
            let what = format!("{}, {when}", row.name);
            assert_near(alpha(scene, "shade"), there, 0.002, &what);
            let is = shift(scene);
            for axis in [0, 1] {
                let away = row.away[way][axis] * (1. - there);
                assert_near(is[axis], away, 0.5, &what);
            }
            // A box outside of the window is not painted.
            if row.away[way] == [0., 0.] {
                // The panel lies in the shade, whose opacity counts for it too.
                let opacity = if row.fades[way] { there * there } else { there };
                assert_near(alpha(scene, "panel"), opacity, 0.002, &what);
            }
        };
        let half = |way: usize| row.lasts[way] as f64 / 2000.;

        check(&mut scene, 0, 0., "it begins to come");
        scene.wait(half(0));
        check(&mut scene, 0, EASE_IN_HALF, "it has half come");
        scene.wait(half(0));
        check(&mut scene, 0, 1., "it has come");

        scene.press("escape");
        check(&mut scene, 1, 1., "it begins to go");
        scene.wait(half(1));
        check(&mut scene, 1, 1. - EASE_OUT_HALF, "it has half gone");
        assert!(!scene.is_dismissed(), "{}", row.name);
        scene.wait(half(1));
        assert!(scene.is_dismissed(), "{}", row.name);
        assert!(!scene.has("panel"), "{}", row.name);
    }
}

/// The panel is seen through the shade that carries it.
#[gpui::test]
fn a_modal_that_slides_fades_with_its_shade(cx: &mut TestAppContext) {
    let edge = json!({ "horizontal": "center", "vertical": "bottom" });
    let slide = json!({ "type": "slide", "duration_milliseconds": 400, "edge": edge });
    let mut scene = moving_modal(cx, &both(slide));
    scene.wait(0.3);
    let there = 0.6220;
    assert_near(alpha(&mut scene, "shade"), there, 0.002, "the shade");
    assert_near(alpha(&mut scene, "panel"), there, 0.002, "the panel");
}

/// 400 by 100, 10 points from its edge of a window of 1000 by 800. A banner slides by its own height,
/// so that the margin keeps a strip of it in sight.
#[gpui::test]
fn a_banner_comes_and_goes_like_in_the_web_sdk(cx: &mut TestAppContext) {
    let slide = |edge: &str| {
        let edge = json!({ "horizontal": "center", "vertical": edge });
        both(json!({ "type": "slide", "duration_milliseconds": 400, "edge": edge }))
    };
    let corner = json!({ "horizontal": "start", "vertical": "top" });
    let explode = both(json!({ "type": "explode", "corner": corner }));
    let fade = both(json!({ "type": "fade" }));
    let rows = [
        ("top", Value::Null, 300, -100.),
        ("bottom", Value::Null, 300, 100.),
        ("bottom", slide("top"), 400, 100.),
        ("bottom", explode, 300, 100.),
        ("bottom", fade, 300, 0.),
    ];
    for (edge, transition, lasts, away) in rows {
        let what = format!("{edge}, {transition}");
        let mut view = banner(edge, json!({}), column(vec![label("Hello")]));
        let placement = &mut view["presentation"]["default_placement"];
        placement["background_color"] = hex("#FFFFFF");
        if !transition.is_null() {
            placement["transition"] = transition;
        }
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, layout(&view));
        scene.resize_window(1000., 800.);
        let home = if edge == "top" { 10. } else { 690. };
        let half = f64::from(lasts) / 2000.;
        let shift = |scene: &mut Scene<'_>| f32::from(scene.at("panel").top()) - home;
        let slides = away != 0.;

        assert_near(shift(&mut scene), away, 0.5, &what);
        scene.wait(half);
        assert_near(shift(&mut scene), away * (1. - EASE_IN_HALF), 0.5, &what);
        let there = if slides { 1. } else { EASE_IN_HALF };
        assert_near(alpha(&mut scene, "panel"), there, 0.002, &what);
        scene.wait(half);
        assert_near(shift(&mut scene), 0., 0.01, &what);
        assert_near(alpha(&mut scene, "panel"), 1., 0.002, &what);

        let view = scene.view.clone();
        view.update_in(scene.cx, |view, window, cx| {
            view.dismiss(Resolution::UserDismissed, window, cx);
        });
        scene.wait(half);
        assert_near(shift(&mut scene), away * EASE_OUT_HALF, 0.5, &what);
        assert_near(alpha(&mut scene, "panel"), 1. - EASE_OUT_HALF, 0.002, &what);
        scene.wait(half);
        assert!(scene.is_dismissed(), "{what}");
    }
}

/// A modal with `web.ignore_shade`, over a page whose button has the focus.
fn shadeless(cx: &mut TestAppContext) -> Scene<'_> {
    let placement = json!({
        "size": { "width": 300, "height": 200 }, "shade_color": hex("#000000"),
        "background_color": hex("#FFFFFF"), "web": { "ignore_shade": true },
    });
    let view = column(vec![button("one", json!({})), button("two", json!({}))]);
    let extra = json!({ "dismiss_on_touch_outside": true });
    let mut scene = Scene::open(cx, layout(&modal(placement, extra, view)));
    scene.resize_window(1000., 800.);
    scene
}

#[gpui::test]
fn a_modal_without_a_shade_leaves_the_app_usable(cx: &mut TestAppContext) {
    let mut scene = shadeless(cx);
    scene.wait(0.1);
    let there = alpha(&mut scene, "panel");
    assert_near(there, EASE_IN_HALF, 0.002, "nothing fades but the panel");
    scene.wait(0.1);
    assert_near(alpha(&mut scene, "shade"), 0., 0., "there is no shade");
    assert_eq!(scene.at("panel").origin, point(px(350.), px(300.)));
    assert_eq!(scene.names_of("Dialog").len(), 1);

    scene.click("host");
    assert_eq!(scene.page.read_with(scene.cx, |page, _| page.clicks), 1);
    scene.click_at(point(px(900.), px(700.)));
    scene.wait(0.5);
    assert!(!scene.is_dismissed(), "a click outside is for the app");
}

#[gpui::test]
fn a_modal_without_a_shade_leaves_the_keyboard_to_the_app(cx: &mut TestAppContext) {
    let mut scene = shadeless(cx);
    scene.wait(0.5);
    assert_eq!(scene.focused(), "Host");
    scene.press("escape");
    assert!(!scene.is_dismissed());
    scene.wait(0.5);
    assert!(!scene.is_dismissed(), "the key was for the app");

    let mut stops = Vec::new();
    for _ in 0..3 {
        scene.press("tab");
        stops.push(scene.focused());
    }
    assert_eq!(stops, ["one label", "two label", "Host"]);

    scene.press("tab escape");
    scene.wait(0.5);
    assert!(scene.is_dismissed(), "the key was for the scene");
    assert_eq!(scene.focused(), "Host");
}

/// Chromium leaves a banner alone while the page has the focus, and Escape in it dismisses it.
#[gpui::test]
fn escape_in_a_banner_dismisses_it(cx: &mut TestAppContext) {
    let view = banner("top", json!({}), column(vec![button("ok", json!({}))]));
    let mut scene = Scene::open(cx, layout(&view));
    scene.wait(0.5);
    scene.press("escape");
    scene.wait(0.5);
    assert!(!scene.is_dismissed(), "the page has the focus");
    scene.press("tab escape");
    scene.wait(0.5);
    assert!(scene.is_dismissed());
}

/// The longer side of the window says which size class it has.
#[gpui::test]
fn a_tall_window_is_not_small(cx: &mut TestAppContext) {
    let place = |width: u32| json!({ "size": { "width": width, "height": 100 } });
    let selectors = json!({ "placement_selectors": [
        { "window_size": "small", "placement": place(100) },
        { "window_size": "medium", "placement": place(200) },
        { "window_size": "large", "placement": place(300) },
    ] });
    let view = modal(place(50), selectors, empty("#FFFFFF"));
    let mut scene = Scene::open(cx, layout(&view));
    for (window, expected) in [
        ([600., 1023.], 100.),
        ([600., 1024.], 200.),
        ([900., 1920.], 300.),
    ] {
        scene.resize_window(window[0], window[1]);
        assert_eq!(scene.at("panel").size.width, px(expected), "{window:?}");
    }
}

#[gpui::test]
fn a_banner_is_a_region(cx: &mut TestAppContext) {
    let view = banner("top", json!({}), column(vec![label("Hello")]));
    let mut scene = Scene::open(cx, layout(&view));
    assert_eq!(scene.names_of("Region").len(), 1);
}

/// As high as its content, which has a list too long for the window and a button below it.
fn long_modal(size: Value) -> airship_layout::model::AirshipLayout {
    let lines = list(
        "vertical",
        vec![
            sized(json!("100%"), json!("auto"), label("first line")),
            sized(json!("100%"), json!(1200), empty("#FFFFFF")),
        ],
    );
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical", "view": lines });
    let mut scroll = sized(json!("100%"), json!("auto"), scroll);
    scroll["margin"] = json!({ "start": 16, "end": 16, "bottom": 8 });
    let bar = sized(json!("100%"), json!(32), button("bar", json!({})));
    let mut body = sized(
        json!("100%"),
        json!("auto"),
        list("vertical", vec![scroll, bar]),
    );
    body["position"] = json!({ "horizontal": "center", "vertical": "center" });
    let view = json!({ "type": "container", "items": [body] });
    layout(&modal(json!({ "size": size }), json!({}), view))
}

/// The Web SDK showed the bar of such a modal at the bottom of the window.
#[gpui::test]
fn a_modal_as_high_as_its_content_scrolls_in_a_small_window(cx: &mut TestAppContext) {
    let sizes = [
        (json!({ "width": "100%", "height": "auto" }), [0., 640.]),
        (
            json!({ "width": "100%", "height": "auto", "max_height": "100%" }),
            [0., 640.],
        ),
        (
            json!({ "width": "90%", "height": "auto", "max_height": 480 }),
            [80., 480.],
        ),
    ];
    for (size, [top, height]) in sizes {
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, long_modal(size));
        scene.resize_window(480., 640.);
        scene.wait(1.);
        let panel = scene.at("panel");
        assert_eq!([panel.top(), panel.size.height], [px(top), px(height)]);
        assert_eq!(scene.at("bar").top(), px(top + height - 32.));
        let area = scene.at("scroll");
        assert_eq!(
            [area.top(), area.bottom()],
            [px(top), px(top + height - 40.)]
        );
        let before = scene.at("first line").top();
        scene.wheel(point(px(240.), px(300.)), point(px(0.), px(-200.)));
        assert_eq!(scene.at("first line").top(), before - px(200.));
        assert_eq!(scene.at("bar").top(), px(top + height - 32.));
        scene.cx.update(|window, _| window.remove_window());
    }
}

/// Read in Chromium in a window of 320 by 480, from scenes with 600 points of content.
#[gpui::test]
fn a_scene_larger_than_the_window_is_cut_where_the_web_sdk_cuts_it(cx: &mut TestAppContext) {
    let auto = |more: Value| merged(json!({ "width": 200, "height": "auto" }), more);
    let fixed = json!({ "width": 200, "height": 600 });
    let (none, some) = (json!({}), json!({ "top": 20, "bottom": 40 }));
    let hugs = auto(json!({}));
    let within = auto(json!({ "max_height": "100%" }));
    let lower = auto(json!({ "max_height": 560 }));
    let rows = [
        ("modal", &hugs, "center", &none, [-60., 600.]),
        ("modal", &hugs, "top", &none, [0., 600.]),
        ("modal", &hugs, "bottom", &none, [-120., 600.]),
        ("modal", &within, "center", &none, [0., 480.]),
        ("modal", &lower, "center", &none, [-40., 560.]),
        ("modal", &hugs, "center", &some, [-70., 600.]),
        ("modal", &fixed, "center", &none, [0., 480.]),
        ("modal", &fixed, "center", &some, [20., 420.]),
        ("banner", &hugs, "bottom", &none, [-120., 600.]),
        ("banner", &fixed, "bottom", &none, [0., 480.]),
        ("banner", &fixed, "bottom", &some, [20., 420.]),
    ];
    for (kind, size, vertical, margin, expected) in rows {
        let mut cx = cx.clone();
        let content = list(
            "vertical",
            vec![sized(json!("100%"), json!(600), empty("#336699"))],
        );
        let placement = json!({
            "size": size,
            "position": { "horizontal": "center", "vertical": vertical },
            "margin": margin,
        });
        let presentation = json!({ "type": kind, "default_placement": placement });
        let scene = json!({ "version": 1, "presentation": presentation, "view": content });
        let mut scene = Scene::open(&mut cx, layout(&scene));
        scene.resize_window(320., 480.);
        scene.wait(1.);
        let panel = scene.at("panel");
        let is = [f32::from(panel.top()), f32::from(panel.size.height)];
        assert_eq!(is, expected, "{kind} {vertical} {placement}");
        scene.cx.update(|window, _| window.remove_window());
    }
}

/// In the Web SDK the page and the focus stay, and nothing glides.
#[gpui::test]
fn a_scene_keeps_what_the_user_did_when_the_window_changes(cx: &mut TestAppContext) {
    let place = |width, height| json!({ "size": { "width": width, "height": height } });
    let landscape = json!({ "placement_selectors": [
        { "orientation": "landscape", "placement": place(json!("80%"), json!("50%")) },
    ] });
    let below = vec![
        button("go", json!({ "button_click": ["pager_next"] })),
        text_input("note", "text", json!({})),
        submit(),
    ];
    let pages = vec![page("one", json!({})), page("two", json!({}))];
    let view = merged(
        form(vec![]),
        json!({ "view": tour(json!({}), pages, below) }),
    );
    let modal = modal(place(json!(300), json!(200)), landscape, view);
    let mut scene = Scene::open(cx, layout(&modal));
    scene.resize_window(480., 640.);
    scene.wait(1.);
    scene.click("go");
    scene.wait(1.);
    scene.fill("note", "typed");
    let focused = scene.focused();
    for (window, panel) in [([900., 600.], [90., 720.]), ([480., 640.], [90., 300.])] {
        scene.resize_window(window[0], window[1]);
        let at = scene.at("panel");
        assert_eq!([at.left(), at.size.width], panel.map(px));
        assert_eq!(scene.at("two text").left(), at.left());
        assert_eq!(scene.focused(), focused);
    }
    scene.hand_in();
    let answers = scene.answers().to_string();
    assert!(answers.contains("typed"), "{answers}");
}

/// What lies over the button of the page.
const COVERS: [&str; 4] = ["nothing", "the panel", "a control", "a scroll area"];

/// A scene that takes 2 s to go. Unless `cover` is nothing it starts in the corner of the window,
/// where the page has its button.
fn covering(kind: &str, cover: &str) -> Value {
    let top = match cover {
        "a control" => button("one", json!({})),
        "a scroll area" => {
            let tall = sized(json!("100%"), json!(900), empty("#EEEEEE"));
            json!({ "type": "scroll_layout", "direction": "vertical", "view": list("vertical", vec![tall]) })
        }
        _ => empty("#FFFFFF"),
    };
    let close = button("no", json!({ "button_click": ["dismiss"] }));
    let view = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(60), top),
            sized(json!("100%"), json!(40), close),
        ],
    );
    let corner = json!({ "horizontal": "start", "vertical": "top" });
    let middle = json!({ "horizontal": "center", "vertical": "center" });
    let placement = json!({
        "size": { "width": 200, "height": 100 }, "background_color": hex("#FFFFFF"),
        "position": if cover == "nothing" { middle } else { corner },
        "shade_color": hex("#000000"), "web": { "ignore_shade": kind == "a modal without a shade" },
        "transition": { "out": { "type": "fade", "duration_milliseconds": 2000 } },
    });
    if kind == "a banner" {
        let placement = json!({ "default_placement": placement });
        return banner("top", placement, view);
    }
    modal(placement, json!({ "dismiss_on_touch_outside": true }), view)
}

/// On the web a press or a turn of the wheel goes through all of a scene on its way out.
#[gpui::test]
fn what_leaves_lets_the_app_have_the_pointer_and_the_keys(cx: &mut TestAppContext) {
    for kind in ["a modal", "a modal without a shade", "a banner"] {
        for cover in COVERS {
            let what = format!("{kind} with {cover} over the button");
            let mut cx = cx.clone();
            let mut scene = Scene::settled(&mut cx, layout(&covering(kind, cover)));
            let host = scene.at("host").center();
            let used = |scene: &mut Scene<'_>| {
                scene.click_at(host);
                scene.wheel(host, point(px(0.), px(-20.)));
                scene
                    .page
                    .read_with(scene.cx, |page, _| (page.clicks, page.wheels))
            };
            if cover != "nothing" {
                assert_eq!(used(&mut scene), (0, 0), "{what}, before");
            }
            scene.click("no");
            scene
                .page
                .update(scene.cx, |page, _| (page.clicks, page.wheels) = (0, 0));
            scene.press("enter");
            for turn in 1..=3 {
                assert_eq!(used(&mut scene), (1 + turn, turn), "{what}, turn {turn}");
                assert!(alpha(&mut scene, "panel") > 0., "{what} still shows");
                scene.wait(0.6);
            }
            assert!(!scene.is_dismissed(), "{what}");
            scene.wait(0.4);
            assert!(scene.is_dismissed(), "{what}");
            assert_eq!(used(&mut scene), (5, 4), "{what}, after");
        }
    }
}
