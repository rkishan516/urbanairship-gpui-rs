//! What the user sees and does with each kind of view.

use airship_layout::environment::LayoutDirection;
use airship_scene_view::{SceneViewEvent, can_display};
use gpui::{Hsla, Modifiers, MouseButton, Pixels, TestAppContext, point, px, rgb, size};
use serde_json::{Value, json};

use crate::sample::*;
#[cfg(windows)]
use crate::selection::in_real_fonts;
use crate::support::{BROWSER_RING, Host, Scene, full};

/// `view` in a form, above a button that hands the form in.
fn asked(view: Value) -> airship_layout::model::AirshipLayout {
    full(with_state(form(vec![view, submit()])))
}

fn option(kind: &str, value: &str) -> Value {
    json!({
        "type": kind, "identifier": value, "reporting_value": value, "style": box_style(),
        "content_description": value,
    })
}

/// A button that only works where there is a next page.
fn off(button: Value) -> Value {
    merged(button, json!({ "enabled": ["pager_next"] }))
}

fn on_the_last_page(view: Value) -> airship_layout::model::AirshipLayout {
    full(tour(
        json!({}),
        vec![page("last", json!({ "view": view }))],
        vec![],
    ))
}

#[gpui::test]
fn a_button_sets_state_and_the_scene_follows(cx: &mut TestAppContext) {
    let view = with_state(column(vec![
        setter("open", "is_open", json!(true)),
        visible_when(label("Secret"), "is_open", json!(true)),
    ]));
    let mut scene = Scene::open(cx, full(view));
    assert!(!scene.has("Secret"));
    scene.click("open");
    assert!(scene.has("Secret"));
}

#[gpui::test]
fn a_button_works_with_the_keyboard(cx: &mut TestAppContext) {
    let view = with_state(column(vec![
        setter("one", "chosen", json!(1)),
        setter("two", "chosen", json!(2)),
        visible_when(label("Second"), "chosen", json!(2)),
    ]));
    let mut scene = Scene::open(cx, full(view));
    scene.press("tab enter");
    assert!(scene.has("Second"));
}

/// The Web SDK leaves 12 points around the content where the button is as large as it.
#[gpui::test]
fn a_label_button_draws_whatever_view_is_its_label(cx: &mut TestAppContext) {
    let button =
        |label: Value| json!({ "type": "label_button", "identifier": "it", "label": label });
    let words = |of: &str| {
        column(vec![
            label(&format!("{of} one")),
            label(&format!("{of} two")),
        ])
    };
    let rows = [
        sized(json!("100%"), json!(20), label("First")),
        sized(json!("100%"), json!("auto"), button(words("tall"))),
        sized(json!("100%"), json!(20), label("Second")),
        sized(
            json!("100%"),
            json!("auto"),
            button(json!({ "type": "empty_view" })),
        ),
        sized(json!("100%"), json!(20), label("Third")),
        sized(json!("100%"), json!(50), button(words("low"))),
        sized(json!("100%"), json!(20), label("Last")),
    ];
    let mut scene = Scene::settled(cx, full(list("vertical", rows.to_vec())));
    let top = |scene: &mut Scene, name: &'static str| scene.at(name).top();
    let first = top(&mut scene, "First");
    let one = top(&mut scene, "tall one");
    assert_eq!(one - first, px(32.));
    let [second, third, last] = ["Second", "Third", "Last"].map(|it| top(&mut scene, it));
    assert_eq!(third - second, px(44.));
    assert_eq!(last - third, px(70.));
    assert_eq!(top(&mut scene, "low one") - third, px(20.));
    assert_eq!(second - scene.at("tall two").bottom(), px(12.));
}

#[gpui::test]
fn image_and_layout_buttons_are_buttons_too(cx: &mut TestAppContext) {
    let tap = |key: &str| json!([{ "type": "tap", "state_actions": [{ "type": "set", "key": key, "value": true }] }]);
    let icon = json!({
        "type": "image_button", "identifier": "icon",
        "image": { "type": "icon", "icon": "close", "color": hex("#000000") },
        "content_description": "Hide",
        "event_handlers": tap("icon"),
    });
    let picture = json!({
        "type": "image_button", "identifier": "picture",
        "image": { "type": "url", "url": "https://example.com/a.png" },
        "event_handlers": tap("picture"),
    });
    let layers = json!([{
        "type": "shape", "shape": { "type": "ellipse", "color": hex("#FF0000") },
    }]);
    let stack = json!({
        "type": "stack_image_button", "identifier": "stack", "items": layers,
        "event_handlers": tap("stack"),
    });
    let nested = json!({
        "type": "button_layout", "identifier": "nested", "view": label("All of this"),
        "event_handlers": tap("nested"),
    });
    let mut items = Vec::new();
    for view in [icon, picture, stack, nested] {
        items.push(sized(json!(100), json!(40), view));
    }
    for key in ["icon", "picture", "stack", "nested"] {
        let sign = visible_when(label(&format!("{key} works")), key, json!(true));
        items.push(sized(json!("100%"), json!("auto"), sign));
    }
    let mut scene = Scene::open(cx, full(with_state(list("vertical", items))));
    for (button, sign) in [
        ("icon", "icon works"),
        ("picture", "picture works"),
        ("stack", "stack works"),
        ("nested", "nested works"),
    ] {
        assert_eq!(scene.at(button).size, size(px(100.), px(40.)));
        assert!(!scene.has(sign));
        scene.click(button);
        assert!(scene.has(sign), "{button}");
    }
    assert_eq!(
        scene.names_of("Button"),
        ["Host", "Hide", "", "", "All of this"]
    );
}

#[gpui::test]
fn a_disabled_button_does_nothing(cx: &mut TestAppContext) {
    let name = text_input("name", "text", json!({ "required": true }));
    let next = merged(
        setter("next", "is_open", json!(true)),
        json!({ "enabled": ["form_validation"] }),
    );
    let secret = visible_when(label("Secret"), "is_open", json!(true));
    let mut scene = Scene::open(cx, full(with_state(form(vec![name, next, secret]))));
    scene.click("next");
    assert!(!scene.has("Secret"));
    scene.fill("name", "Ada");
    scene.click("next");
    assert!(scene.has("Secret"));
}

#[gpui::test]
fn the_keyboard_reaches_a_disabled_button(cx: &mut TestAppContext) {
    let name = text_input("name", "text", json!({ "required": true }));
    let mut scene = Scene::settled(cx, asked(name));
    scene.reports();
    scene.press("tab");
    assert_eq!(scene.focused(), "send label");
    assert_eq!(scene.lines_around("send"), BROWSER_RING);
    scene.press("enter space");
    assert_eq!(scene.reports(), [] as [Value; 0]);
}

#[gpui::test]
fn a_button_keeps_its_look_under_the_pointer(cx: &mut TestAppContext) {
    let red = json!({ "background_color": hex("#FF0000") });
    let mut scene = Scene::settled(cx, full(column(vec![button("go", red)])));
    let at_rest = scene.background_of("go");
    assert_eq!(at_rest, Some(gpui::rgb(0xFF0000).into()));
    let middle = scene.at("go").center();
    scene.hover(middle);
    assert_eq!(scene.background_of("go"), at_rest);
    scene.start_drag(middle, Default::default());
    assert_eq!(scene.background_of("go"), at_rest, "while it is held");
}

/// The colours are the ones that the Web SDK shows on the same yellow page.
#[gpui::test]
fn a_button_that_is_off_is_pale_as_a_whole(cx: &mut TestAppContext) {
    let grey = json!({ "background_color": hex("#CCCCCC") });
    let icon = json!({ "type": "icon", "icon": "close", "color": hex("#000000") });
    let blue = json!({ "type": "rectangle", "color": hex("#0000FF"), "aspect_ratio": 1 });
    let red = sized(json!(50), json!(20), empty("#FF0000"));
    let frame = json!({ "border": { "stroke_width": 4, "stroke_color": hex("#0000FF") } });
    let buttons = [
        button("label", grey.clone()),
        button("bare", json!({})),
        merged(
            json!({ "type": "image_button", "identifier": "icon", "image": icon }),
            grey,
        ),
        json!({ "type": "stack_image_button", "identifier": "stack", "items": [
            { "type": "shape", "shape": blue },
        ] }),
        json!({
            "type": "button_layout", "identifier": "nested", "background_color": hex("#00AA00"),
            "view": { "type": "container", "items": [centered(red)] },
        }),
        button("framed", frame),
    ];
    let items = buttons.map(|button| sized(json!(100), json!(40), off(button)));
    let yellow = json!({ "background_color": hex("#FFFF00") });
    let view = merged(list("vertical", items.into()), yellow);
    let mut scene = Scene::settled(cx, on_the_last_page(view));
    let mut color = |button: &'static str, x: f32, y: f32| {
        let corner = scene.at(button).origin;
        scene.color_at(corner + point(px(x), px(y)))
    };
    assert_eq!(color("label", 2., 2.), 0xECEC4E);
    assert_eq!(color("bare", 2., 2.), 0xFFFF61, "on white");
    assert_eq!(color("icon", 2., 2.), 0xFFFF61, "white, not its colour");
    assert_eq!(color("stack", 50., 20.), 0x9E9E61);
    assert_eq!(
        color("stack", 2., 2.),
        0xFFFF00,
        "nothing around the picture"
    );
    assert_eq!(color("nested", 2., 2.), 0x9EDF00);
    assert_eq!(color("nested", 50., 20.), 0xFF9E00, "a box in a box");
    assert_eq!(color("framed", 2., 2.), 0x9E9E61, "the border");
}

#[gpui::test]
fn a_button_that_is_off_shows_what_lies_below_it(cx: &mut TestAppContext) {
    let blue = sized(json!(100), json!(40), empty("#0000FF"));
    let above = sized(json!(100), json!(40), off(button("go", json!({}))));
    let view = json!({ "type": "container", "items": [centered(blue), centered(above)] });
    let mut scene = Scene::settled(cx, on_the_last_page(view));
    let corner = scene.at("go").origin;
    assert_eq!(scene.color_at(corner + point(px(2.), px(2.))), 0x6161FF);
}

#[gpui::test]
fn a_link_in_a_label_opens_its_address(cx: &mut TestAppContext) {
    let view = column(vec![label("[Read more](https://example.com/more)")]);
    let mut scene = Scene::open(cx, full(view));
    let text = scene.at("[Read more](https://example.com/more)");
    scene.click_at(text.origin + point(px(20.), px(8.)));
    assert_eq!(scene.urls(), ["https://example.com/more"]);
    scene.press("tab enter");
    assert_eq!(scene.urls(), ["https://example.com/more"], "by keyboard");
}

const LINK: &str = "[Read more](https://example.com/more)";

/// Its words are in the middle, where [`Scene::click`] goes.
fn link() -> Value {
    merged(
        label(LINK),
        json!({ "text_appearance": { "alignment": "center" } }),
    )
}

/// Goes by Tab to the link and presses Enter. The control around it has the same name and comes
/// first.
fn enter_link(scene: &mut Scene<'_>) {
    let stops = (0..6).map(|_| {
        scene.press("tab");
        scene.stop()
    });
    assert!(stops.filter(|stop| stop == "Read more").nth(1).is_some());
    scene.press("enter");
}

/// One that is off leaves the link alone.
#[gpui::test]
fn a_link_in_a_button_presses_the_button(cx: &mut TestAppContext) {
    let layout = |view| json!({ "type": "button_layout", "identifier": "go", "view": view });
    let words = || button("go", json!({ "label": link() }));
    for (view, is_on) in [
        (words(), true),
        (layout(link()), true),
        (layout(column(vec![link()])), true),
        (off(words()), false),
        (off(layout(link())), false),
    ] {
        for by_mouse in [true, false] {
            let mut cx = cx.clone();
            let mut scene = Scene::settled(&mut cx, on_the_last_page(column(vec![view.clone()])));
            scene.take_events();
            if by_mouse {
                scene.click("go");
            } else {
                enter_link(&mut scene);
            }
            let events = scene.take_events();
            let is_tap = |event: &SceneViewEvent| {
                matches!(event, SceneViewEvent::Report { report, .. }
                    if report.event_type() == "in_app_button_tap")
            };
            let opens = |event: &SceneViewEvent| matches!(event, SceneViewEvent::OpenUrl(_));
            let count = |is: &dyn Fn(&SceneViewEvent) -> bool| {
                events.iter().filter(|event| is(event)).count()
            };
            let done = (count(&is_tap), count(&opens));
            let expected = if is_on { (1, 0) } else { (0, 1) };
            assert_eq!(done, expected, "by mouse: {by_mouse}, {view}");
        }
    }
}

/// The places of the mouse from where it is pressed.
type Way = &'static [(f32, f32)];

/// From 4 px on a browser drags the link away, and no click comes wherever that ends. A page
/// that can be dragged itself keeps its links.
#[gpui::test]
fn a_dragged_link_presses_no_button(cx: &mut TestAppContext) {
    let layout = json!({ "type": "button_layout", "identifier": "go", "view": link() });
    let ways: [(bool, Way, usize); 8] = [
        (false, &[(2., 0.)], 1),
        (false, &[(3., 3.)], 1),
        (false, &[(4., 0.)], 0),
        (false, &[(0., -4.)], 0),
        (false, &[(8., 0.), (0., 0.)], 0),
        // To the end of the button, where no words are.
        (false, &[(90., 0.)], 0),
        (false, &[(0., 300.), (90., 0.)], 0),
        (true, &[(4., 0.)], 1),
    ];
    for button in [button("go", json!({ "label": link() })), layout] {
        let view = list("vertical", vec![sized(json!(200), json!(40), button)]);
        for (is_on_page, way, taps) in ways {
            let mut cx = cx.clone();
            let view = if is_on_page {
                let pages = [&view, &empty("#FFFFFF")].map(|it| page("one", json!({ "view": it })));
                tour(json!({}), pages.into(), vec![])
            } else {
                view.clone()
            };
            let mut scene = Scene::settled(&mut cx, full(view));
            scene.take_events();
            let start = scene.at("go").center();
            scene.press_down(start, 1, Modifiers::none());
            let way = way.iter().map(|(x, y)| start + point(px(*x), px(*y)));
            let end = way.clone().next_back().unwrap();
            for to in way.clone() {
                let keys = Modifiers::none();
                scene.cx.simulate_mouse_move(to, MouseButton::Left, keys);
            }
            scene.release(end);
            let reports = scene.reports();
            let tapped = reports.iter().filter(|it| it[0] == "in_app_button_tap");
            let way: Vec<_> = way.map(|to| to - start).collect();
            assert_eq!(tapped.count(), taps, "{way:?}, on a page: {is_on_page}");
            // The next click is one again, once it is not the second of a double click.
            scene.wait(0.1);
            scene.click("go");
            let reports = scene.reports();
            assert!(reports.iter().any(|it| it[0] == "in_app_button_tap"));
        }
    }
}

/// As when the window loses the mouse during the press.
#[gpui::test]
fn a_press_on_a_link_without_a_release_keeps_no_click_from_the_next_button(
    cx: &mut TestAppContext,
) {
    let line = |view| sized(json!(200), json!(40), view);
    let buttons = vec![
        line(button("go", json!({ "label": link() }))),
        line(button("other", json!({}))),
    ];
    let view = list("vertical", buttons);
    for moved in [0., 8.] {
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, full(view.clone()));
        let (start, other) = (scene.at("go").center(), scene.at("other").center());
        scene.press_down(start, 1, Modifiers::none());
        let to = start + point(px(moved), px(0.));
        let keys = Modifiers::none();
        scene.cx.simulate_mouse_move(to, MouseButton::Left, keys);
        scene.take_events();
        scene.press_down(other, 1, keys);
        scene.release(other);
        let reports = scene.reports();
        let tapped = reports.iter().filter(|it| it[0] == "in_app_button_tap");
        assert_eq!(tapped.count(), 1, "after {moved} px");
    }
}

#[gpui::test]
fn a_link_in_a_toggle_layout_switches_the_toggle(cx: &mut TestAppContext) {
    let view = json!({ "type": "basic_toggle_layout", "identifier": "news", "view": link() });
    let mut scene = Scene::settled(cx, asked(view));
    scene.click(LINK);
    enter_link(&mut scene);
    scene.press("enter");
    assert_eq!(scene.urls(), [""; 0]);
    scene.hand_in();
    assert_eq!(scene.answers(), json!({ "news": true }));
}

/// As in Edge: a link leaves its keys to a control around it. Another view that can be tapped hears
/// of them too, a container only of enter.
#[gpui::test]
fn a_key_on_a_link_runs_what_the_link_is_in(cx: &mut TestAppContext) {
    let tap = || {
        let set = json!({ "type": "set", "key": "outer", "value": "yes" });
        json!({ "event_handlers": [{ "type": "tap", "state_actions": [set] }] })
    };
    let around = |kind: &str| {
        let outer = merged(tap(), json!({ "type": kind, "identifier": "outer" }));
        let place = json!({ "position": { "horizontal": "center", "vertical": "center" } });
        let item = |place| merged(sized(json!("100%"), json!(40), link()), place);
        match kind {
            "none" => link(),
            "container" => merged(outer, json!({ "items": [item(place)] })),
            "linear_layout" => {
                let items = vec![item(json!({}))];
                merged(outer, json!({ "direction": "vertical", "items": items }))
            }
            "label_button" => merged(outer, json!({ "label": link() })),
            _ => merged(outer, json!({ "view": link() })),
        }
    };
    // For enter and for space: whether the outer view runs. Then whether enter opens the link.
    let cases = [
        ("none", [false, false], true),
        ("container", [true, false], true),
        ("linear_layout", [true, true], true),
        ("label_button", [true, true], false),
        ("button_layout", [true, true], false),
        ("basic_toggle_layout", [true, true], false),
    ];
    for (outer, runs, opens) in cases {
        for (key, runs, opens) in [
            ("enter", runs[0], opens),
            ("shift-enter", runs[0], opens),
            ("space", runs[1], false),
            ("ctrl-space", runs[1], false),
        ] {
            let ran = visible_when(label("outer ran"), "outer", json!("yes"));
            let view = sized(json!("100%"), json!(60), around(outer));
            let views = list("vertical", vec![sized(json!("100%"), json!(20), ran), view]);
            let mut scene = Scene::settled(cx, full(with_state(views)));
            for _ in 0..6 {
                if scene.stop() == "Read more" && scene.focused_role() == "Link" {
                    break;
                }
                scene.press("tab");
            }
            assert_eq!(scene.focused_role(), "Link", "{outer}");
            scene.press(key);
            let done = (scene.has("outer ran"), !scene.urls().is_empty());
            assert_eq!(done, (runs, opens), "{key} in {outer}");
        }
    }
}

#[gpui::test]
fn a_translated_label_shows_the_words_of_the_host(cx: &mut TestAppContext) {
    let text = merged(label("Hello"), json!({ "ref": "greeting" }));
    let host = crate::support::Host {
        words: [("greeting", "Guten Tag")].into(),
        ..Default::default()
    };
    let mut scene = Scene::with(cx, full(column(vec![text])), host, |_| {});
    assert_eq!(scene.names_of("Dialog"), ["Guten Tag"]);
}

/// As browsers read it out.
#[gpui::test]
fn a_heading_that_names_no_level_is_of_the_second(cx: &mut TestAppContext) {
    let heading = json!({ "accessibility_role": { "type": "heading" } });
    let texts = vec![label("Today"), merged(label("News"), heading)];
    let mut scene = Scene::open(cx, full(column(texts)));
    assert_eq!(scene.names_of("Dialog"), ["News"]);
    let spoken = scene.spoken().into_iter();
    let levels = spoken.filter(|node| node["role"] == "Heading");
    let levels: Vec<_> = levels.map(|node| node["level"].clone()).collect();
    assert_eq!(levels, [2]);
}

#[gpui::test]
fn checkboxes_choose_several(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        asked(json!({
            "type": "checkbox_controller", "identifier": "foods",
            "min_selection": 1, "max_selection": 2,
            "view": column(vec![
                option("checkbox", "fish"), option("checkbox", "rice"), option("checkbox", "beans"),
            ]),
        })),
    );
    scene.click("fish");
    scene.click("rice");
    scene.click("beans");
    scene.hand_in();
    assert_eq!(
        scene.answers(),
        json!({ "foods": ["fish", "rice", "beans"] }),
        "the maximum is no limit"
    );
}

#[gpui::test]
fn radio_buttons_choose_one(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        asked(json!({
            "type": "radio_input_controller", "identifier": "color",
            "view": column(vec![option("radio_input", "red"), option("radio_input", "blue")]),
        })),
    );
    scene.click("red");
    scene.press("tab space");
    scene.hand_in();
    assert_eq!(scene.answers(), json!({ "color": "blue" }));
}

fn switch() -> Value {
    let toggle_colors = json!({ "on": hex("#00AA00"), "off": hex("#AAAAAA") });
    json!({
        "type": "toggle", "identifier": "news", "content_description": "News",
        "style": { "type": "switch", "toggle_colors": toggle_colors },
    })
}

#[gpui::test]
fn a_switch_turns_on_and_off(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(switch()));
    let is_on = |scene: &mut Scene<'_>| scene.named("News")["toggled"].clone();
    let off = is_on(&mut scene);
    scene.click("news");
    assert_ne!(is_on(&mut scene), off);
    scene.click("news");
    assert_eq!(is_on(&mut scene), off);
    scene.click("news");
    scene.hand_in();
    assert_eq!(scene.answers(), json!({ "news": true }));
}

#[derive(Debug, PartialEq)]
struct Part {
    /// Left, top, width and height in the view.
    place: [f32; 4],
    /// The radii, from the top left to the bottom left.
    corners: [f32; 4],
    /// The width of the line on the top, right, bottom and left. A part without
    /// a line is filled.
    line: [f32; 4],
}

/// What is painted in this colour, from the left to the right of the view.
fn parts(scene: &mut Scene<'_>, view: &'static str, color: u32) -> Vec<Part> {
    let corner = scene.at(view).origin;
    let color = Hsla::from(rgb(color));
    let mut parts: Vec<Part> = Vec::new();
    scene.cx.update(|window, _| {
        let scale = window.scale_factor();
        for quad in window.painted_quads() {
            let is_filled = quad.background == color.into();
            if !is_filled && quad.border_color != color {
                continue;
            }
            let points = |it: gpui::ScaledPixels| it.as_f32() / scale;
            let (at, size) = (quad.bounds.origin, quad.bounds.size);
            let (radii, line) = (quad.corner_radii, quad.border_widths);
            let part = Part {
                place: [
                    points(at.x) - f32::from(corner.x),
                    points(at.y) - f32::from(corner.y),
                    points(size.width),
                    points(size.height),
                ],
                corners: [
                    radii.top_left,
                    radii.top_right,
                    radii.bottom_right,
                    radii.bottom_left,
                ]
                .map(points),
                line: [line.top, line.right, line.bottom, line.left].map(points),
            };
            // A box with round corners is painted in pieces. The last ones know
            // its corners.
            match parts.last_mut() {
                Some(last) if last.place == part.place => *last = part,
                _ => parts.push(part),
            }
        }
    });
    parts.sort_by(|a, b| a.place[0].total_cmp(&b.place[0]));
    parts
}

/// The places are those of the Web SDK 2.25.2, which does not mirror the figure
/// where text runs from right to left.
#[gpui::test]
fn a_switch_is_a_figure_at_the_start_of_its_box(cx: &mut TestAppContext) {
    let mut expect = |[width, height]: [Value; 2], direction, left: f32| {
        let switch = list("vertical", vec![sized(width, height, switch())]);
        let layout = full(form(vec![switch]));
        let mut scene = Scene::with(cx, layout, Host::default(), move |options| {
            options.environment.direction = direction;
        });
        scene.wait(0.5);
        let ring = Part {
            place: [left, 6., 20., 20.],
            corners: [10.; 4],
            line: [2.; 4],
        };
        let bar = Part {
            place: [left + 18., 10., 14., 12.],
            corners: [0., 6., 6., 0.],
            line: [0.; 4],
        };
        assert_eq!(parts(&mut scene, "news", 0xAAAAAA), [ring, bar]);
        scene.click("news");
        let bar = Part {
            place: [left, 10., 14., 12.],
            corners: [6., 0., 0., 6.],
            line: [2., 0., 2., 2.],
        };
        let circle = Part {
            place: [left + 12., 6., 20., 20.],
            corners: [10.; 4],
            line: [0.; 4],
        };
        assert_eq!(parts(&mut scene, "news", 0x00AA00), [bar, circle]);
        assert_eq!(parts(&mut scene, "news", 0xAAAAAA), []);
        scene.at("news").size
    };
    // The figure stands on the baseline of a row, whose room for descenders is below it.
    let auto = [json!("auto"), json!("auto")];
    let own = expect(auto, LayoutDirection::LeftToRight, 0.);
    assert_eq!(own.width, px(32.));
    assert!((own.height - px(35.2)).abs() < px(0.3), "{own:?}");
    let large = [json!(60), json!(40)];
    expect(large.clone(), LayoutDirection::LeftToRight, 0.);
    expect(large, LayoutDirection::RightToLeft, 28.);
    let small = [json!(30), json!(20)];
    expect(small, LayoutDirection::LeftToRight, 0.);
}

/// The sizes are those of the Web SDK 2.25.2, where the mark also covers what is below the item.
#[gpui::test]
fn the_mark_of_a_toggle_is_a_square_as_wide_as_its_item(cx: &mut TestAppContext) {
    let auto = || json!("auto");
    for ([width, height], item, side) in [
        ([json!(40), json!(20)], [40., 20.], 40.),
        ([json!(20), json!(40)], [20., 40.], 20.),
        ([json!(40), auto()], [40., 24.], 40.),
        ([auto(), json!(40)], [24., 40.], 24.),
        ([auto(), auto()], [24., 24.], 24.),
    ] {
        let toggle = sized(width, height, option("toggle", "news"));
        let below = sized(json!(60), json!(60), empty("#FFFFFF"));
        let layout = full(form(vec![list("vertical", vec![toggle, below])]));
        let mut scene = Scene::settled(cx, layout);
        assert_eq!(scene.at("news").size, size(px(item[0]), px(item[1])));
        let marks = scene.boxes("news", 0xDDDDDD);
        assert_eq!(marks, [[0., 0., side, side]], "in {item:?}");
    }
}

/// The Web SDK 2.25.2 draws these in a square of 100 units, of which the figure takes 32.
#[gpui::test]
fn a_checkbox_that_looks_like_a_switch_grows_with_its_item(cx: &mut TestAppContext) {
    let auto = || json!("auto");
    for (kind, controller) in [
        ("checkbox", "checkbox_controller"),
        ("radio_input", "radio_input_controller"),
    ] {
        for ([width, height], item, left, unit) in [
            ([auto(), auto()], [300., 300.], 0., 3.),
            ([json!("50%"), auto()], [150., 150.], 0., 1.5),
            ([json!(50), auto()], [50., 50.], 0., 0.5),
            ([auto(), json!(50)], [50., 50.], 0., 0.5),
            ([json!(100), json!(50)], [100., 50.], 25., 0.5),
        ] {
            let look = merged(option(kind, "a"), json!({ "style": switch()["style"] }));
            let choices = list("vertical", vec![sized(width, height, look)]);
            let choices = json!({ "type": controller, "identifier": "chosen", "view": choices });
            let choices = sized(json!(300), json!(400), choices);
            let mut scene = Scene::settled(cx, full(form(vec![list("vertical", vec![choices])])));
            assert_eq!(scene.at("a").size, size(px(item[0]), px(item[1])), "{kind}");
            let places = |scene: &mut Scene<'_>, color| {
                let parts = parts(scene, "a", color).into_iter();
                parts.map(|part| part.place).collect::<Vec<_>>()
            };
            let place =
                |x: f32, y, width, height| [left + x * unit, y * unit, width * unit, height * unit];
            let ring = place(0., 6., 20., 20.);
            let bar = place(18., 10., 14., 12.);
            assert_eq!(places(&mut scene, 0xAAAAAA), [ring, bar], "{kind}");
            scene.click("a");
            let bar = place(0., 10., 14., 12.);
            let thumb = place(12., 6., 20., 20.);
            assert_eq!(places(&mut scene, 0x00AA00), [bar, thumb], "{kind}");
        }
    }
}

/// The Web SDK leaves both out, and the border takes no room.
#[gpui::test]
fn a_toggle_layout_has_no_background_and_no_border(cx: &mut TestAppContext) {
    let look = json!({
        "background_color": hex("#0000FF"),
        "border": { "stroke_width": 4, "stroke_color": hex("#FF0000") },
    });
    let inner = sized(json!(50), json!(20), empty("#00AA00"));
    let inner = json!({ "type": "container", "items": [centered(inner)] });
    let toggle = |kind: &str, extra: Value| {
        let toggle = json!({ "type": kind, "identifier": "own", "view": inner });
        merged(merged(toggle, look.clone()), extra)
    };
    let within =
        |kind: &str, view: Value| json!({ "type": kind, "identifier": "chosen", "view": view });
    let value = json!({ "reporting_value": "a" });
    for view in [
        toggle("basic_toggle_layout", json!({})),
        within(
            "checkbox_controller",
            toggle("checkbox_toggle_layout", value.clone()),
        ),
        within(
            "radio_input_controller",
            toggle("radio_input_toggle_layout", value.clone()),
        ),
    ] {
        let view = sized(json!(50), json!(20), view);
        let mut scene = Scene::settled(cx, full(form(vec![list("vertical", vec![view])])));
        assert_eq!(scene.boxes("own", 0x0000FF), [[0.; 4]; 0]);
        assert_eq!(parts(&mut scene, "own", 0xFF0000), []);
        assert_eq!(scene.boxes("own", 0x00AA00), [[0., 0., 50., 20.]]);
    }
}

/// As on the web, where the look decides for all but radio buttons.
#[gpui::test]
fn a_screen_reader_calls_a_toggle_what_it_looks_like(cx: &mut TestAppContext) {
    let both = |kind: &str| {
        let slide = json!({ "style": switch()["style"] });
        column(vec![
            option(kind, "box"),
            merged(option(kind, "slide"), slide),
        ])
    };
    let chosen =
        |kind: &str, view: Value| json!({ "type": kind, "identifier": "chosen", "view": view });
    let checkboxes = chosen("checkbox_controller", both("checkbox"));
    let radio_buttons = chosen("radio_input_controller", both("radio_input"));
    for (view, roles) in [
        (both("toggle"), ["CheckBox", "Switch"]),
        (checkboxes, ["CheckBox", "Switch"]),
        (radio_buttons, ["RadioButton"; 2]),
    ] {
        let mut scene = Scene::open(cx, asked(view));
        let found = ["box", "slide"].map(|name| scene.named(name)["role"].clone());
        assert_eq!(found, roles);
    }
}

#[gpui::test]
fn toggle_layouts_choose_with_a_view_of_their_own(cx: &mut TestAppContext) {
    let plan = |name: &str| {
        json!({
            "type": "radio_input_toggle_layout", "identifier": name, "reporting_value": name,
            "view": label(&format!("{name} plan")),
        })
    };
    let news = json!({
        "type": "basic_toggle_layout", "identifier": "news", "view": label("News, please"),
    });
    let plans = json!({
        "type": "radio_input_controller", "identifier": "plan",
        "view": column(vec![plan("basic"), plan("pro")]),
    });
    let mut scene = Scene::open(cx, asked(column(vec![news, plans])));
    assert_eq!(scene.names_of("Switch"), ["News, please"]);
    assert_eq!(scene.names_of("RadioButton"), ["basic plan", "pro plan"]);
    scene.click("News, please");
    scene.click("basic");
    scene.click("pro");
    scene.hand_in();
    assert_eq!(scene.answers(), json!({ "news": true, "plan": "pro" }));
}

/// As pale as the Web SDK 2.25.2 draws it, once for everything in it.
#[gpui::test]
fn an_input_that_is_off_is_pale(cx: &mut TestAppContext) {
    let blue = json!({ "background_color": hex("#0000FF") });
    let inner = merged(label("Agree"), blue.clone());
    let views = [
        switch(),
        json!({ "type": "basic_toggle_layout", "identifier": "agree", "view": inner }),
        text_input("name", "text", json!({})),
        sizes(json!({})),
        merged(rating(json!({})), json!({ "required": false })),
    ];
    let views = views.map(|view| merged(view, blue.clone()));
    let mut scene = Scene::open(cx, asked(column(views.into())));
    let names = ["news", "Agree", "name", "size", "rating", "score-1"];
    let strengths = |scene: &mut Scene<'_>| {
        names.map(|name| scene.background_of(name).unwrap().as_solid().unwrap().a)
    };
    scene.wait(0.5);
    assert_eq!(strengths(&mut scene), [1.; 6]);
    scene.click("send");
    scene.wait(1.5);
    assert_eq!(strengths(&mut scene), [0.38; 6]);
}

/// A score with numbers from 0 to 2, unless `style` says otherwise.
fn rating(style: Value) -> Value {
    let plain = json!({
        "type": "number_range", "start": 0, "end": 2, "spacing": 4, "bindings": bindings(),
    });
    json!({ "type": "score", "identifier": "rating", "required": true, "style": merged(plain, style) })
}

#[gpui::test]
fn a_score_takes_the_last_number_that_was_chosen(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(rating(json!({ "end": 10 }))));
    scene.click("score-3");
    scene.click("score-9");
    scene.hand_in();
    assert_eq!(scene.answers(), json!({ "rating": 9 }));
}

#[gpui::test]
fn a_score_can_start_at_a_fraction(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(rating(json!({ "start": 0.5, "end": 3 }))));
    assert_eq!(scene.names_of("RadioButton"), ["0.5", "1.5", "2.5"]);
    scene.click("score-1.5");
    scene.hand_in();
    assert_eq!(scene.answers(), json!({ "rating": 1.5 }));
}

/// Compares a score with the one that the Web SDK 2.25.2 shows, which has this
/// area and squares of this side. Each line is the number of its squares and
/// the place of the first one.
fn expect_squares(
    cx: &mut TestAppContext,
    [width, height]: [Value; 2],
    style: Value,
    [area_width, area_height, side]: [f32; 3],
    lines: &[(usize, f32, f32)],
) {
    let score = sized(width, height, rating(style.clone()));
    let mut scene = Scene::open(cx, full(list("vertical", vec![score])));
    let area = scene.at("rating");
    let near = |found: Pixels, wanted: f32| (f32::from(found) - wanted).abs() < 0.6;
    assert!(
        near(area.size.width, area_width) && near(area.size.height, area_height),
        "{style}: {area:?}"
    );
    let places = lines.iter().flat_map(|(count, left, top)| {
        (0..*count).map(move |index| (left + index as f32 * (side + 4.), *top))
    });
    for (number, (left, top)) in NUMBERS.into_iter().zip(places) {
        let found = scene.at(number) - area.origin;
        assert!(
            near(found.left(), left)
                && near(found.top(), top)
                && near(found.size.width, side)
                && near(found.size.height, side),
            "{style}: {number} is at {found:?} instead of {left}, {top}"
        );
    }
}

const NUMBERS: [&str; 11] = [
    "score-0", "score-1", "score-2", "score-3", "score-4", "score-5", "score-6", "score-7",
    "score-8", "score-9", "score-10",
];

fn digits(font_size: f64) -> Value {
    let look = json!({ "shapes": [], "text_appearance": { "font_size": font_size } });
    json!({ "bindings": { "selected": look, "unselected": look } })
}

fn wrapped(last: i64, most: Value) -> Value {
    json!({ "end": last, "wrapping": { "line_spacing": 6, "max_items_per_line": most } })
}

#[gpui::test]
fn the_numbers_of_a_score_are_squares_in_the_middle_of_their_line(cx: &mut TestAppContext) {
    let auto = || [json!(464), json!("auto")];
    expect_squares(cx, auto(), json!({}), [464., 44., 44.], &[(3, 162., 0.)]);
    let high = [json!(464), json!(100)];
    expect_squares(cx, high, json!({}), [464., 100., 44.], &[(3, 162., 0.)]);
    let flat = [json!(464), json!(20)];
    expect_squares(cx, flat, json!({}), [464., 20., 20.], &[(3, 198., 0.)]);
    let many = json!({ "end": 10 });
    expect_squares(cx, auto(), many, [464., 38.5, 38.5], &[(11, 0., 0.)]);
    let larger = [464., 57.6, 57.6];
    expect_squares(cx, auto(), digits(24.), larger, &[(3, 141.6, 0.)]);
    expect_squares(cx, auto(), digits(40.), [464., 66., 66.], &[(3, 129., 0.)]);
    let mut mixed = digits(14.);
    mixed["bindings"]["selected"] = digits(40.)["bindings"]["selected"].clone();
    expect_squares(cx, auto(), mixed, [464., 66., 66.], &[(3, 129., 0.)]);
}

#[gpui::test]
fn the_numbers_of_a_score_that_wraps_do_not_shrink(cx: &mut TestAppContext) {
    let narrow = [json!(200), json!("auto")];
    let lines = [(4, 6., 0.), (4, 6., 50.), (3, 30., 100.)];
    let free = json!(null);
    expect_squares(cx, narrow, wrapped(10, free), [200., 144., 44.], &lines);
    let high = [json!(400), json!(200)];
    let lines = [(6, 58., 53.), (2, 154., 103.)];
    expect_squares(cx, high, wrapped(7, json!(6)), [400., 200., 44.], &lines);
    let flat = [json!(400), json!(40)];
    let line = [(8, 10., -2.)];
    expect_squares(cx, flat, wrapped(7, json!(0)), [400., 40., 44.], &line);
    let large = merged(digits(40.), wrapped(7, json!(null)));
    let auto = [json!(400), json!("auto")];
    let lines = [(4, 2., 0.), (4, 2., 102.)];
    expect_squares(cx, auto, large, [400., 198., 96.], &lines);
    let hugging = [json!("auto"), json!("auto")];
    let lines = [(3, 74., 0.), (3, 74., 50.)];
    expect_squares(cx, hugging, wrapped(5, json!(3)), [288., 94., 44.], &lines);
}

#[gpui::test]
fn the_numbers_of_a_score_begin_where_the_text_does(cx: &mut TestAppContext) {
    let layout = full(column(vec![rating(json!({}))]));
    let mut scene = Scene::with(cx, layout, Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    assert!(scene.at("score-0").left() > scene.at("score-1").right());
    assert!(scene.at("score-1").left() > scene.at("score-2").right());
}

/// The Web SDK shows such a scene with an empty score.
#[gpui::test]
fn a_score_without_a_first_or_last_number_is_empty(cx: &mut TestAppContext) {
    for missing in ["start", "end"] {
        let mut score = rating(json!({}));
        score["style"].as_object_mut().unwrap().remove(missing);
        let layout = full(column(vec![label("Rate us"), score]));
        assert_eq!(can_display(&layout, &Host::default()), Ok(()), "{missing}");
        let mut scene = Scene::open(cx, layout);
        assert!(scene.has("Rate us") && scene.has("rating"), "{missing}");
        assert!(!scene.has("score-0") && !scene.has("score-2"), "{missing}");
    }
}

/// A dropdown that asks for a size.
fn sizes(extra: Value) -> Value {
    let sizes = json!({
        "type": "dropdown_input", "identifier": "size", "place_holder": "Pick one",
        "content_description": "Size",
        "text_appearance": { "font_size": 14, "color": hex("#000000") },
        "options": { "type": "default", "options": [
            { "reporting_value": "s", "label": "Small" },
            { "reporting_value": "m", "label": "Medium" },
            { "reporting_value": "l", "label": "Large" },
        ] },
    });
    merged(sizes, extra)
}

#[gpui::test]
fn a_screen_reader_counts_the_options_of_a_dropdown(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(sizes(json!({ "required": true }))));
    scene.click("size");
    let wanted = [
        "ListBox",
        "  ListBoxOption Small, 1 of 3",
        "  ListBoxOption Medium, 2 of 3",
        "  ListBoxOption Large, 3 of 3",
    ];
    assert_eq!(scene.outline("ListBox"), wanted);
}

#[gpui::test]
fn a_dropdown_offers_its_options(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(sizes(json!({ "required": true }))));
    scene.click("size");
    assert_eq!(
        scene.names_of("ListBoxOption"),
        ["Small", "Medium", "Large"],
        "the list is open"
    );
    scene.press("down down enter");
    scene.hand_in();
    let answer = scene.answers();
    assert!(
        ["m", "l"].contains(&answer["size"].as_str().unwrap()),
        "{answer}"
    );
}

#[gpui::test]
fn the_first_entry_of_a_dropdown_takes_the_answer_back(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(sizes(json!({}))));
    scene.click("size");
    assert_eq!(
        scene.names_of("ListBoxOption"),
        ["Pick one", "Small", "Medium", "Large"]
    );
    scene.press("end enter");
    assert_eq!(scene.named("Size")["value"], "Large");
    scene.click("size");
    scene.press("home enter");
    assert_eq!(scene.named("Size")["value"], "Pick one");
    scene.hand_in();
    assert_eq!(scene.answers(), json!({ "size": "" }));
}

#[gpui::test]
fn a_dropdown_without_a_placeholder_starts_with_an_empty_entry(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(sizes(json!({ "place_holder": null }))));
    scene.click("size");
    assert_eq!(
        scene.names_of("ListBoxOption"),
        ["", "Small", "Medium", "Large"]
    );
}

#[gpui::test]
fn text_inputs_take_text_of_every_kind(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        asked(column(vec![
            text_input("name", "text", json!({ "place_holder": "Your name" })),
            text_input("age", "number", json!({})),
            text_input("story", "text_multiline", json!({})),
        ])),
    );
    scene.fill("name", "Ada");
    scene.press("tab");
    scene.cx.simulate_input("36");
    scene.fill("story", "Once");
    let one_row = scene.at("story").size.height;
    scene.press("enter");
    scene.cx.simulate_input("upon");
    let grown = (scene.at("story").size.height - one_row).as_f32();
    assert!((grown - 18.4).abs() <= 1., "a second row of {grown}");
    scene.hand_in();
    let answers = scene.answers();
    assert_eq!(answers["name"], "Ada");
    assert_eq!(answers["story"], "Once\nupon");
    assert_eq!(answers["age"], "36");
}

#[gpui::test]
fn a_grid_puts_more_beside_each_other_when_it_is_wide(cx: &mut TestAppContext) {
    let space = json!({ "type": "fixed", "space": 10 });
    let grid = json!({
        "type": "grid_layout", "identifier": "cards",
        "config": { "columns": { "type": "fixed", "count": 1 }, "column_spacing": space },
        "grid_state": { "conditions": { "size": [
            { "width": { "at_least": 600 }, "value": "wide" }, { "value": "narrow" },
        ] } },
        "view_overrides": { "config": [{
            "when_state_matches": {
                "scope": ["$grids", "current", "conditions"], "key": "size",
                "value": { "equals": "wide" },
            },
            "value": { "columns": { "type": "fixed", "count": 2 }, "column_spacing": space },
        }] },
        "items": [{ "view": label("a") }, { "view": label("b") }],
    });
    let mut scene = Scene::open(cx, full(column(vec![grid])));
    scene.resize_window(800., 600.);
    assert_eq!(scene.at("a").origin.y, scene.at("b").origin.y);
    assert_eq!(scene.at("b").left() - scene.at("a").right(), px(10.));
    scene.resize_window(500., 600.);
    assert!(scene.at("a").origin.y < scene.at("b").origin.y);
    assert_eq!(scene.at("a").size.width, px(500.));
}

#[gpui::test]
fn a_scroll_layout_scrolls(cx: &mut TestAppContext) {
    let tall = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(2000), empty("#00FF00")),
            sized(json!("100%"), json!(40), button("last", json!({}))),
        ],
    );
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical", "view": tall });
    let mut scene = Scene::open(cx, full(scroll));
    let before = scene.at("last").origin.y;
    let middle = scene.at("panel").center();
    scene.wheel(middle, point(px(0.), px(-300.)));
    assert_eq!(scene.at("last").origin.y, before - px(300.));
}

/// The Web SDK 2.25.2 puts half the height of an "x" and a twentieth of the square between the
/// middle and the baseline. In the font of the tests an "x" is 0.516 of the size high, and a line
/// is 0.618 of the 0.275 for descenders above the baseline.
#[gpui::test]
fn a_number_of_a_score_stands_where_a_browser_puts_it(cx: &mut TestAppContext) {
    let look =
        json!({ "shapes": [], "text_appearance": { "font_size": 20, "styles": ["underlined"] } });
    let style = json!({ "end": 0, "bindings": { "selected": look, "unselected": look } });
    let score = sized(json!(300), json!(100), rating(style));
    let mut scene = Scene::settled(cx, full(list("vertical", vec![score])));
    let square = scene.at("score-0");
    assert_eq!(square.size, size(px(48.), px(48.)));
    let lines = scene.cx.update(|window, _| window.painted_underlines());
    let [line] = &lines[..] else {
        panic!("{} lines", lines.len());
    };
    let scale = scene.cx.update(|window, _| window.scale_factor());
    let left = line.bounds.left().as_f32() / scale - square.left().as_f32();
    let top = line.bounds.top().as_f32() / scale - square.top().as_f32();
    let baseline = top + 0.618 * 0.275 * 20.;
    assert!((baseline - 31.56).abs() < 0.3, "{baseline}");
    assert!((left - 18.).abs() < 0.3, "{left}");
}

/// Measured with the Web SDK 2.25.2 in Edge 159, on a page in Verdana. Its "0" is 12.7 px wide, and
/// that of Segoe UI 10.8 px.
#[cfg(windows)]
#[test]
fn a_number_of_a_score_has_the_font_of_the_app_unless_the_scene_names_one() {
    for (families, wanted) in [
        (json!(null), 12.7),
        (json!([]), 12.7),
        (json!(["Source Sans 3", "Segoe UI"]), 12.7),
        (json!(["Segoe UI"]), 10.8),
    ] {
        let look = json!({ "shapes": [], "text_appearance": {
            "font_size": 20, "styles": ["underlined"], "font_families": families,
        } });
        let style = json!({ "end": 0, "bindings": { "selected": look, "unselected": look } });
        let score = sized(json!(300), json!(100), rating(style));
        in_real_fonts(full(list("vertical", vec![score])), |scene| {
            scene.page.update(scene.cx, |page, cx| {
                page.font = Some("Verdana");
                cx.notify();
            });
            scene.cx.run_until_parked();
            let (lines, scale) = scene
                .cx
                .update(|window, _| (window.painted_underlines(), window.scale_factor()));
            let [line] = &lines[..] else {
                panic!("{} lines", lines.len());
            };
            let width = line.bounds.size.width.as_f32() / scale;
            assert!((width - wanted).abs() < 0.6, "{families}: {width}");
        });
    }
}

#[gpui::test]
fn a_screen_reader_counts_the_numbers_of_a_score(cx: &mut TestAppContext) {
    let score = merged(
        rating(json!({})),
        json!({ "content_description": "Rating" }),
    );
    let mut scene = Scene::open(cx, asked(score));
    let wanted = [
        "RadioGroup Rating",
        "  RadioButton 0, 1 of 3",
        "  RadioButton 1, 2 of 3",
        "  RadioButton 2, 3 of 3",
    ];
    assert_eq!(scene.outline("RadioGroup"), wanted);
}

/// The Web SDK names this button "Close" in spite of the override, see `docs/parity.md`.
#[gpui::test]
fn a_translated_description_goes_before_a_plain_one(cx: &mut TestAppContext) {
    let told = json!({
        "type": "label_button", "identifier": "close", "label": label("Close test"),
        "content_description": "Plain",
        "localized_content_description": { "ref": "no_such_key", "fallback": "Close" },
        "event_handlers": [{ "type": "tap", "state_actions": [] }],
    });
    let mut changed = told.clone();
    changed["view_overrides"]["content_description"] = json!([{ "value": "Changed" }]);
    let mut plain = told.clone();
    plain["localized_content_description"].take();
    let mut wordless = told.clone();
    wordless["localized_content_description"]["fallback"] = json!("");
    let mut cleared = told.clone();
    cleared["view_overrides"]["content_description"] = json!([{ "value": "" }]);
    for (button, wanted) in [
        (told, "Close"),
        (changed, "Changed"),
        (plain, "Plain"),
        (wordless, "Plain"),
        (cleared, "Close"),
    ] {
        let mut scene = Scene::open(cx, full(column(vec![button])));
        assert_eq!(scene.names_of("Button"), ["Host", wanted]);
    }
}

#[gpui::test]
fn a_score_prefers_its_plain_description(cx: &mut TestAppContext) {
    let words = json!({
        "content_description": "Rating",
        "localized_content_description": { "ref": "no_such_key", "fallback": "Other" },
    });
    let mut scene = Scene::open(cx, asked(merged(rating(json!({})), words)));
    assert_eq!(scene.outline("RadioGroup")[0], "RadioGroup Rating");
}

#[gpui::test]
fn a_score_takes_more_than_a_hundred_numbers(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(rating(wrapped(119, json!(10)))));
    scene.click("score-119");
    scene.hand_in();
    assert_eq!(scene.answers()["rating"], 119);
}

/// The server decides about the numbers, and each one is an element.
#[gpui::test]
fn a_score_draws_a_limited_number_of_numbers(cx: &mut TestAppContext) {
    let wrapping = json!({ "line_spacing": 2, "max_items_per_line": u32::MAX });
    let endless = rating(json!({ "end": u32::MAX - 1, "wrapping": wrapping }));
    let mut scene = Scene::open(cx, asked(endless));
    scene.click("score-7");
    scene.hand_in();
    assert_eq!(scene.answers()["rating"], 7);
}

/// Sizes that no screen has.
#[gpui::test]
fn huge_sizes_do_no_harm(cx: &mut TestAppContext) {
    for huge in [1e6, 1e39, 1e308] {
        let mut big = label("Hi");
        big["text_appearance"]["font_size"] = json!(huge);
        big["text_appearance"]["line_height_multiplier"] = json!(huge);
        let icon = json!({
            "type": "icon_view",
            "icon": { "type": "icon", "icon": "close", "color": hex("#000000"), "scale": huge },
        });
        let mut edged = empty("#ff0000");
        let edge = json!({ "radius": huge, "stroke_width": huge, "stroke_color": hex("#000000") });
        edged["border"] = edge;
        for view in [big, icon, edged] {
            let views = vec![
                sized(json!(huge), json!(huge), view.clone()),
                sized(json!("100%"), json!("auto"), view),
            ];
            let mut scene = Scene::open(cx, full(list("vertical", views)));
            scene.wait(0.1);
        }
    }
}

#[gpui::test]
fn letters_have_a_largest_size(cx: &mut TestAppContext) {
    let mut big = label("Hi");
    big["text_appearance"]["font_size"] = json!(1e6);
    let view = list("vertical", vec![sized(json!("100%"), json!("auto"), big)]);
    let mut scene = Scene::open(cx, full(view));
    let height = scene.at("Hi").size.height;
    assert!(height > px(400.) && height < px(3000.), "{height:?}");
}

/// A button in a corner, with a label that shows only when a key is set that nothing sets.
fn with_hidden_label(width: Value, height: Value) -> airship_layout::model::AirshipLayout {
    let hidden = visible_when(label("Hidden"), "never", json!(true));
    let it = json!({ "type": "label_button", "identifier": "it", "label": hidden });
    full(with_state(list("vertical", vec![sized(width, height, it)])))
}

/// The room around the label stays in the Web SDK, where the button is a box of 24 by 24 points.
#[gpui::test]
fn a_button_keeps_the_room_around_a_label_that_is_hidden(cx: &mut TestAppContext) {
    let auto = || json!("auto");
    for (width, height, expected) in [
        (auto(), auto(), (24., 24.)),
        (json!(200), auto(), (200., 24.)),
        (auto(), json!(60), (24., 60.)),
        (json!(200), json!(60), (200., 60.)),
    ] {
        let mut scene = Scene::settled(cx, with_hidden_label(width, height));
        let expected = size(px(expected.0), px(expected.1));
        assert_eq!(scene.at("it").size, expected);
    }
}

/// `changes` to the label of a button, stated in the label or in an override that applies.
fn with_label(
    changes: &Value,
    size: (Value, Value),
    overrides: bool,
) -> airship_layout::model::AirshipLayout {
    let mut words = label("Hi");
    if overrides {
        let when = json!({ "key": "never", "value": { "is_present": false } });
        for (key, value) in changes.as_object().expect("changes") {
            words["view_overrides"][key] = json!([{ "when_state_matches": when, "value": value }]);
        }
    } else {
        words = merged(words, changes.clone());
    }
    let it = json!({ "type": "label_button", "identifier": "it", "label": words });
    full(with_state(list(
        "vertical",
        vec![sized(size.0, size.1, it)],
    )))
}

/// The Web SDK colours the box of the words, 12 px inside a button that is as large as they are,
/// and all of a button that has a size.
#[gpui::test]
fn the_label_of_a_button_has_its_own_background_and_border(cx: &mut TestAppContext) {
    let auto = || (json!("auto"), json!("auto"));
    let plain = Scene::settled(cx, with_label(&json!({}), auto(), false))
        .at("it")
        .size;
    let (width, height) = (f32::from(plain.width), f32::from(plain.height));
    let fill = json!({ "background_color": hex("#ffee00") });
    let lined = merged(
        fill.clone(),
        json!({ "border": { "stroke_width": 3, "stroke_color": hex("#0000ff") } }),
    );
    for overrides in [false, true] {
        let mut scene = Scene::settled(cx, with_label(&fill, auto(), overrides));
        assert_eq!(scene.at("it").size, plain);
        let words = [12., 12., width - 24., height - 24.];
        assert_eq!(scene.boxes("it", 0xffee00), [words]);

        let mut scene = Scene::settled(cx, with_label(&lined, auto(), overrides));
        assert_eq!(scene.at("it").size, plain + size(px(6.), px(6.)));
        let around = [12., 12., width - 18., height - 18.];
        assert_eq!(scene.boxes("it", 0xffee00), [around]);
        let corner = scene.at("it").origin + point(px(13.), px(13.));
        assert_eq!(scene.color_at(corner), 0x0000ff);

        let mut scene = Scene::settled(cx, with_label(&lined, (json!(200), json!(60)), overrides));
        assert_eq!(scene.at("it").size, size(px(200.), px(60.)));
        assert_eq!(scene.boxes("it", 0xffee00), [[0., 0., 200., 60.]]);
        let corner = scene.at("it").origin + point(px(1.), px(1.));
        assert_eq!(scene.color_at(corner), 0x0000ff);
    }
}

#[gpui::test]
fn an_override_changes_the_words_of_a_button(cx: &mut TestAppContext) {
    let look = json!({ "font_size": 40, "color": hex("#000000"), "alignment": "center" });
    let icon = json!({
        "type": "floating", "space": 8,
        "icon": { "type": "icon", "icon": "checkmark", "color": hex("#000000"), "scale": 1 },
    });
    for changes in [
        json!({ "text": "Quite long words" }),
        json!({ "text_appearance": look }),
        json!({ "icon_start": icon }),
    ] {
        let sizes = [false, true].map(|overrides| {
            let auto = (json!("auto"), json!("auto"));
            Scene::settled(cx, with_label(&changes, auto, overrides))
                .at("it")
                .size
        });
        let auto = (json!("auto"), json!("auto"));
        let plain = Scene::settled(cx, with_label(&json!({}), auto, false))
            .at("it")
            .size;
        assert_eq!(sizes[0], sizes[1], "{changes}");
        assert!(sizes[0].width > plain.width, "{changes}");
    }
}
