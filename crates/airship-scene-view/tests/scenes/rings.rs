//! What shows where the keyboard is. The numbers are those of a browser.

use gpui::{TestAppContext, point, px};
use serde_json::json;

use crate::banner::message;
use crate::sample::*;
use crate::support::{BROWSER_RING, Scene, full, layout};

const BLUE: u32 = 0x0078d7;

#[gpui::test]
fn a_focused_button_has_the_ring_of_a_browser(cx: &mut TestAppContext) {
    let view = column(vec![button("one", json!({})), button("two", json!({}))]);
    let mut scene = Scene::settled(cx, full(view));
    scene.press("tab");
    assert_eq!(scene.lines_around("two"), BROWSER_RING);
    assert_eq!(scene.lines_around("one"), []);
}

#[gpui::test]
fn a_ring_stays_while_the_mouse_moves(cx: &mut TestAppContext) {
    let view = column(vec![button("one", json!({})), button("two", json!({}))]);
    let mut scene = Scene::settled(cx, full(view));
    scene.press("tab");
    let other = scene.at("one").center();
    scene.hover(other);
    assert_eq!(scene.lines_around("two"), BROWSER_RING);
    scene.click("one");
    assert_eq!(scene.lines_around("one"), []);
    assert_eq!(scene.lines_around("two"), []);
}

#[gpui::test]
fn a_ring_lies_over_the_border_of_a_control(cx: &mut TestAppContext) {
    let border = |width: u32| json!({ "border": { "stroke_width": width, "stroke_color": hex("#336699"), "radius": 5 } });
    let view = column(vec![button("thin", border(1)), button("thick", border(6))]);
    let mut scene = Scene::settled(cx, full(view));
    let ring = [(0xffffff, 2., 1.), (0x101010, 2., 0.)];
    scene.press("tab");
    assert_eq!(scene.lines_around("thick")[1..], ring);
    scene.press("tab");
    assert_eq!(scene.lines_around("thin")[1..], ring);
}

#[gpui::test]
fn every_kind_of_choice_has_the_ring(cx: &mut TestAppContext) {
    let score = json!({
        "type": "score", "identifier": "rating",
        "style": { "type": "number_range", "start": 1, "end": 2, "spacing": 2, "bindings": bindings() },
    });
    let toggle = json!({ "type": "toggle", "identifier": "news", "style": box_style() });
    let toggle = list("vertical", vec![sized(json!(40), json!(40), toggle)]);
    let view = form(vec![toggle, score]);
    let mut scene = Scene::settled(cx, full(view));
    scene.press("tab");
    assert_eq!(scene.lines_around("score-1"), BROWSER_RING);
    scene.press("shift-tab");
    assert_eq!(scene.lines_around("news"), BROWSER_RING);
}

/// It lies over the background and the scroll bar of the area, and below what is in the area.
#[gpui::test]
fn a_scroll_area_has_a_blue_line_inside_its_edge(cx: &mut TestAppContext) {
    let items = vec![
        sized(json!("100%"), json!(100), empty("#336699")),
        sized(json!("100%"), json!(3000), label("Text")),
    ];
    let scroll = json!({
        "type": "scroll_layout", "direction": "vertical",
        "background_color": hex("#EEEEEE"),
        "view": list("vertical", items),
    });
    let mut scene = Scene::settled(cx, full(scroll));
    let left = scene.at("scroll").origin;
    let right = scene.at("scrollbar").top_right();
    let on_the_box = left + point(px(1.), px(50.));
    let below_the_box = left + point(px(1.), px(200.));
    let beside_the_line = left + point(px(3.), px(200.));
    let on_the_bar = right + point(px(-1.), px(200.));
    let places = [on_the_box, below_the_box, beside_the_line, on_the_bar];
    let colors = |scene: &mut Scene| places.map(|place| scene.color_at(place));
    assert_eq!(colors(&mut scene), [0x336699, 0xeeeeee, 0xeeeeee, 0xfcfcfc]);
    scene.press("tab");
    assert_eq!(colors(&mut scene), [0x336699, BLUE, 0xeeeeee, BLUE]);
}

#[gpui::test]
fn a_page_has_no_ring(cx: &mut TestAppContext) {
    let pages = ["one", "two"].map(|name| page(name, json!({})));
    let mut scene = Scene::settled(cx, modal_of(tour(json!({}), pages.into(), vec![])));
    scene.press("a");
    assert_eq!(scene.stop(), "page: one text");
    assert_eq!(scene.lines_around("pages"), []);
}

/// What is in the box covers the half of the ring that lies inside, if it has a colour.
#[gpui::test]
fn the_rings_of_a_pager_and_its_controller_lie_below_the_page(cx: &mut TestAppContext) {
    for (view, color) in [(empty("#EEEEEE"), 0xeeeeee), (label("Hello"), 0x101010)] {
        let mut cx = cx.clone();
        let pages = vec![page("only", json!({ "view": view }))];
        let mut scene = Scene::settled(
            &mut cx,
            modal_of(tour(json!({}), pages, vec![label("Below")])),
        );
        for (keys, name) in [("a", "controller"), ("tab", "pages")] {
            scene.press(keys);
            assert_eq!(scene.lines_around(name), BROWSER_RING, "{name}");
            let inside = scene.at(name).origin + point(px(0.5), px(50.));
            assert_eq!(scene.color_at(inside), color, "{name}");
        }
    }
}

/// The Web SDK never runs the tap handlers of a pager. It is one stop, as without them.
#[gpui::test]
fn a_tap_handler_of_a_pager_does_nothing(cx: &mut TestAppContext) {
    let tap = json!({ "event_handlers": [
        { "type": "tap", "state_actions": [{ "type": "set", "key": "k", "value": "x" }] },
    ] });
    let pages = vec![page("only", json!({ "view": empty("#EEEEEE") }))];
    let tapped = visible_when(label("Tapped"), "k", json!("x"));
    let below = vec![tapped, merged(button("go", json!({})), tap.clone())];
    let mut scene = Scene::settled(cx, modal_of(with_state(tour(tap, pages, below))));
    scene.press("a");
    assert_eq!(scene.stop(), "controller");
    scene.press("tab");
    assert_eq!(scene.lines_around("pages"), BROWSER_RING);
    let inside = scene.at("pages").origin + point(px(0.5), px(50.));
    assert_eq!(scene.color_at(inside), 0xeeeeee);
    for key in ["enter", "space"] {
        scene.press(key);
        assert!(!scene.has("Tapped"), "{key}");
    }
    scene.click("pages");
    assert!(!scene.has("Tapped"));
    let stops = scene.round();
    assert_eq!(
        stops.iter().filter(|it| *it == "pager").count(),
        1,
        "{stops:?}"
    );
    scene.click("go");
    assert!(scene.has("Tapped"));
}

#[gpui::test]
fn a_pager_does_not_cut_its_ring(cx: &mut TestAppContext) {
    let border = json!({ "radius": 12, "stroke_width": 4, "stroke_color": hex("#336699") });
    for (border, out, ring) in [(json!({}), 0., 1.5), (border, 4., 0.5)] {
        let mut cx = cx.clone();
        let pages = json!([page("only", json!({ "view": empty("#EEEEEE") }))]);
        let pager = json!({ "type": "pager", "items": pages, "border": border });
        let mut pager = sized(json!("100%"), json!(80), pager);
        pager["margin"] = json!({ "start": 20, "top": 20 });
        let rows = vec![sized(json!("100%"), json!(60), empty("#CC2222")), pager];
        let view = json!({
            "type": "pager_controller", "identifier": "pages", "view": list("vertical", rows),
        });
        let mut scene = Scene::settled(&mut cx, modal_of(view));
        let pages = scene.at("pages");
        let outside = [
            pages.origin + point(px(-out - ring), px(30.)),
            pages.origin + point(px(30.), px(-out - ring)),
            pages.bottom_left() + point(px(30.), px(out + ring)),
        ];
        assert_eq!(outside.map(|at| scene.shows_line_at(at)), [false; 3]);
        scene.press("a");
        scene.press("tab");
        assert_eq!(outside.map(|at| scene.shows_line_at(at)), [true; 3]);
    }
}

#[gpui::test]
fn a_focused_input_has_a_paler_border_and_no_ring(cx: &mut TestAppContext) {
    let border = json!({ "border": { "stroke_width": 1, "stroke_color": hex("#336699") } });
    let choice = json!({
        "type": "dropdown_input", "identifier": "size",
        "text_appearance": { "font_size": 14, "color": hex("#000000") },
        "options": [{ "label": "Small", "reporting_value": "s" }],
    });
    let view = form(vec![
        text_input("name", "text", border.clone()),
        merged(choice, border),
    ]);
    let mut scene = Scene::settled(cx, full(view));
    let strength = |scene: &mut Scene, name| scene.quad_of(name).unwrap().border_color.a;
    let mut look = |keys: &'static str| {
        scene.press(keys);
        let (name, size) = (strength(&mut scene, "name"), strength(&mut scene, "size"));
        assert!(!scene.lines_around("name").contains(&BROWSER_RING[1]));
        (name, size)
    };
    assert_eq!(look("tab"), (1., 0.7));
    assert_eq!(look("tab"), (0.7, 1.));
    scene.click("name");
    assert_eq!(strength(&mut scene, "name"), 0.7);
}

#[gpui::test]
fn the_ring_of_a_banner_shows_outside_of_it(cx: &mut TestAppContext) {
    let actions = json!({ "open_url": "https://example.com" });
    let mut scene = Scene::settled(cx, message(json!({ "actions": actions })));
    scene.press("tab");
    assert_eq!(scene.lines_around("panel"), BROWSER_RING);
    let panel = scene.at("panel");
    // It lies at the top of the window, where there is no room for a ring.
    let below = panel.bottom_left() + point(px(100.), px(1.5));
    assert!(scene.shows_line_at(below), "the banner does not cut it");
}

#[gpui::test]
fn a_dialog_without_anything_to_focus_has_the_ring_itself(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, modal_of(column(vec![label("Hello")])));
    assert_eq!(scene.lines_around("panel"), []);
    scene.press("a");
    assert_eq!(scene.lines_around("panel"), BROWSER_RING);
    let panel = scene.at("panel");
    let edge = panel.origin + point(px(-1.5), px(100.));
    assert!(scene.shows_line_at(edge), "the dialog does not cut it");
}

/// A focused dialog of 200 by 200 points with this border.
fn focused_dialog(cx: &mut TestAppContext, border: serde_json::Value) -> Scene<'_> {
    let placement = json!({ "size": { "width": 200, "height": 200 }, "border": border });
    let view = column(vec![label("Hello")]);
    let mut scene = Scene::settled(cx, layout(&modal(placement, json!({}), view)));
    scene.press("a");
    scene
}

/// From a corner of the box inwards, the ring ends after 13.4 points and the border after 13.8.
#[gpui::test]
fn the_ring_of_a_dialog_lies_over_its_round_border(cx: &mut TestAppContext) {
    let border = json!({ "radius": 40, "stroke_width": 3, "stroke_color": hex("#336699") });
    let mut scene = focused_dialog(cx, border);
    let panel = scene.at("panel");
    let shown = [12.6, 13.65].map(|inset| {
        let inset = point(px(inset), px(inset));
        [panel.origin + inset, panel.bottom_right() - inset].map(|at| scene.color_at(at))
    });
    assert_eq!(shown, [[0x101010; 2], [0x336699; 2]]);
}

#[gpui::test]
fn a_ring_goes_around_the_corners_as_they_fit(cx: &mut TestAppContext) {
    for (radius, ring) in [(20, 21.), (100, 101.), (300, 101.)] {
        let mut scene = focused_dialog(cx, json!({ "radius": radius }));
        let radii = scene.radii_around("panel");
        assert!(!radii.is_empty());
        assert!(radii.iter().all(|it| *it == ring), "{radius}: {radii:?}");
    }
}

#[gpui::test]
fn a_dialog_with_a_stop_has_no_ring(cx: &mut TestAppContext) {
    let link = label("[Help](https://example.com)");
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical", "view": label("Text") });
    // Its box has a ring, which is not to be taken for that of the dialog.
    let tour = tour(json!({}), vec![page("only", json!({}))], vec![]);
    let views = [
        column(vec![button("ok", json!({}))]),
        column(vec![link]),
        scroll,
        list("vertical", vec![sized(json!("50%"), json!(100), tour)]),
        form(vec![text_input("name", "text", json!({}))]),
    ];
    for view in views {
        let kind = view.to_string();
        let mut scene = Scene::settled(cx, modal_of(view));
        scene.press("a");
        assert_eq!(scene.lines_around("panel"), [], "{kind}");
    }
}

/// A white dialog in the middle of the window.
fn modal_of(view: serde_json::Value) -> airship_layout::model::AirshipLayout {
    let placement = json!({
        "size": { "width": 300, "height": 200 },
        "background_color": hex("#FFFFFF"),
    });
    layout(&modal(placement, json!({}), view))
}

/// A border with a colour gets paler instead, however thin it is.
#[gpui::test]
fn a_focused_field_has_a_blue_line_unless_its_border_has_a_colour(cx: &mut TestAppContext) {
    const WHITE: u32 = 0xffffff;
    const BLACK: u32 = 0;
    let color = hex("#336699");
    // The colours 1 px and 2.5 px inside the edge, without and with the focus.
    let cases = [
        (json!({}), [WHITE, WHITE], [BLUE, WHITE]),
        (json!({ "radius": 12 }), [WHITE, WHITE], [BLUE, WHITE]),
        (json!({ "stroke_width": 3 }), [BLACK, BLACK], [BLUE, BLACK]),
        (
            json!({ "stroke_color": color }),
            [WHITE, WHITE],
            [WHITE, WHITE],
        ),
        (
            json!({ "stroke_color": color, "stroke_width": 3 }),
            [0x336699, 0x336699],
            [0x7094b8, 0x7094b8],
        ),
    ];
    for (border, without, with) in cases {
        let look = json!({ "border": border });
        let dropdown = json!({
            "type": "dropdown_input", "identifier": "size",
            "text_appearance": { "font_size": 14, "color": hex("#000000") },
            "options": { "type": "default", "options": [{ "reporting_value": "s", "label": "S" }] },
        });
        let views = [
            text_input("one", "text", look.clone()),
            text_input("many", "text_multiline", look.clone()),
            merged(dropdown, look),
        ];
        let fields = views.map(|view| sized(json!(200), json!(50), view));
        let view = form(vec![list("vertical", fields.into())]);
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, full(view));
        let names = ["one", "many", "size"];
        for focused in names {
            for name in names {
                let edge = scene.at(name).origin + point(px(0.), px(25.));
                let colors = [1., 2.5].map(|x| scene.color_at(edge + point(px(x), px(0.))));
                let expected = if name == focused { with } else { without };
                assert_eq!(colors, expected, "{name} at {focused}, {border}");
            }
            scene.press("tab");
        }
    }
}

/// The figure is as high as the control is wide. That of a checkbox in a controller is not.
#[gpui::test]
fn the_ring_of_a_toggle_goes_around_its_square_figure(cx: &mut TestAppContext) {
    const RING: u32 = 0x101010;
    const FIGURE: u32 = 0xdddddd;
    let look = json!({ "identifier": "own", "reporting_value": "a", "style": box_style() });
    let kind = |kind: &str| merged(look.clone(), json!({ "type": kind }));
    let checkbox = json!({
        "type": "checkbox_controller", "identifier": "all", "view": kind("checkbox"),
    });
    let border = json!({ "radius": 20, "stroke_width": 2, "stroke_color": hex("#ff0000") });
    let with_border = merged(kind("toggle"), json!({ "border": border }));
    for (view, bottom) in [(kind("toggle"), 180.), (with_border, 178.), (checkbox, 50.)] {
        let below = sized(json!(180), json!(150), label("Below"));
        let view = list("vertical", vec![sized(json!(180), json!(50), view), below]);
        let mut scene = Scene::settled(cx, full(form(vec![view])));
        scene.press("tab");
        let own = scene.at("own").origin;
        let below = own + point(px(90.5), px(bottom + 0.5));
        let is_ring = scene.color_at(below) == RING || scene.paths_at(below).contains(&RING);
        assert!(is_ring, "{bottom}");
        let mut color = |y: f32| scene.color_at(own + point(px(90.5), px(y)));
        assert_eq!(color(bottom - 5.), FIGURE, "{bottom}");
        assert_eq!(color(25.), FIGURE, "{bottom}");
    }
}

/// It is 32 points wide and high in every size of the toggle, and nothing cuts it.
#[gpui::test]
fn the_ring_of_a_toggle_goes_around_a_switch_that_is_larger(cx: &mut TestAppContext) {
    const RING: u32 = 0x101010;
    const SWITCH: u32 = 0xaa0000;
    let colors = json!({ "on": hex("#00aa00"), "off": hex("#aa0000") });
    let toggle = json!({
        "type": "toggle", "identifier": "own",
        "style": { "type": "switch", "toggle_colors": colors },
    });
    let border = json!({ "radius": 12, "stroke_width": 2, "stroke_color": hex("#0000ff") });
    let square = merged(border.clone(), json!({ "radius": 0 }));
    for (border, inset) in [(json!({}), 0.), (square, 2.), (border, 2.)] {
        let case = border.to_string();
        let view = merged(toggle.clone(), json!({ "border": border }));
        let below = sized(json!(180), json!(150), label("Below"));
        let view = list("vertical", vec![sized(json!(24), json!(24), view), below]);
        let mut scene = Scene::settled(cx, full(form(vec![view])));
        let own = scene.at("own").origin;
        let at = |x: f32, y: f32| own + point(px(inset + x), px(inset + y));
        // Over the right side of the border, and beyond it.
        for x in [21., 27.] {
            assert_eq!(scene.color_at(at(x, 16.)), SWITCH, "{case}: {x}");
        }
        scene.press("tab");
        for (x, y) in [(32.5, 16.), (16., 32.5)] {
            let is_ring =
                scene.color_at(at(x, y)) == RING || scene.paths_at(at(x, y)).contains(&RING);
            assert!(is_ring, "{case}: {x}, {y}");
        }
    }
}

#[gpui::test]
fn the_ring_of_a_button_that_is_off_is_as_pale_as_the_button(cx: &mut TestAppContext) {
    let off = json!({ "enabled": ["form_validation"], "background_color": hex("#336699") });
    let mut field = text_input("name", "text", json!({}));
    field["required"] = json!(true);
    let view = form(vec![button("off", off), field]);
    let mut scene = Scene::settled(cx, modal_of(view));
    scene.press("a");
    assert_eq!(scene.lines_around("off"), BROWSER_RING);
    let own = scene.at("off");
    let edge = point(own.left(), own.center().y);
    assert_eq!(scene.color_at(edge + point(px(0.5), px(0.))), 0x74808c);
}

/// Only what is beside the letters shows.
#[gpui::test]
fn the_rows_of_a_label_cut_the_ring_of_a_link(cx: &mut TestAppContext) {
    const TEXT: &str = "a [link](https://example.com) b";
    let words = label(TEXT);
    let on_button = merged(button("own", json!({})), json!({ "label": words.clone() }));
    for (height, view) in [
        (json!("auto"), words.clone()),
        (json!(100), words),
        (json!(100), on_button),
    ] {
        let is_button = view["type"] == "label_button";
        let case = format!("{height}, {}", view["type"]);
        let view = list("vertical", vec![sized(json!(200), height, view)]);
        let mut scene = Scene::settled(cx, modal_of(view));
        scene.press("tab");
        let name = if is_button { "own" } else { TEXT };
        let middle = scene.at(name).center().y.as_f32();
        let lines = scene.lines_in_sight(0x101010);
        assert!(!lines.is_empty(), "{case}");
        for [_, top, _, bottom] in lines {
            // A row of 14 points is 16.8 high.
            let is_in_row = (top - middle).abs() < 9.5 && (bottom - middle).abs() < 9.5;
            assert!(is_in_row, "{case}: {top} to {bottom} around {middle}");
        }
    }
}

/// The cut is at whole pixels, wherever the last letter ends.
#[gpui::test]
fn the_ring_of_a_link_does_not_show_behind_the_end_of_its_row(cx: &mut TestAppContext) {
    for word in ["l", "li", "lin", "link", "links"] {
        let words = label(&format!("[{word}](https://example.com)"));
        let view = list("vertical", vec![sized(json!("100%"), json!("auto"), words)]);
        let mut scene = Scene::settled(cx, modal_of(view));
        scene.press("tab");
        let lines = scene.lines_in_sight(0x101010);
        let ends = lines.iter().map(|[_, _, right, _]| *right);
        // The screen of the tests has two pixels for each point.
        let end = ends.reduce(f32::max).expect("a ring") * 2.;
        assert_eq!(end, end.round(), "{word}: {lines:?}");
    }
}

/// The Web SDK has an `<input>` in each of the first ones, and a browser marks those.
#[gpui::test]
fn a_click_gives_a_ring_to_a_choice_and_not_to_a_button(cx: &mut TestAppContext) {
    let look = json!({ "identifier": "own", "reporting_value": "a", "style": box_style() });
    let kind = |kind: &str| merged(look.clone(), json!({ "type": kind }));
    let within =
        |controller: &str, view| json!({ "type": controller, "identifier": "all", "view": view });
    let score = json!({
        "type": "score", "identifier": "rating",
        "style": { "type": "number_range", "start": 0, "end": 2, "spacing": 4, "bindings": bindings() },
    });
    let switch = json!({
        "type": "switch",
        "toggle_colors": { "on": hex("#00AA00"), "off": hex("#AAAAAA") },
    });
    let on = BROWSER_RING.to_vec();
    for (view, name, ring) in [
        (
            within("checkbox_controller", kind("checkbox")),
            "own",
            on.clone(),
        ),
        (
            within("radio_input_controller", kind("radio_input")),
            "own",
            on.clone(),
        ),
        (score, "score-1", on),
        (
            merged(kind("toggle"), json!({ "style": switch })),
            "own",
            vec![],
        ),
        (button("own", json!({})), "own", vec![]),
    ] {
        let beside = sized(json!(50), json!(50), button("other", json!({})));
        let view = list("vertical", vec![sized(json!(180), json!(50), view), beside]);
        let mut scene = Scene::settled(cx, full(form(vec![view])));
        scene.click("other");
        scene.click(name);
        assert_eq!(scene.lines_around(name), ring, "{name}");
        scene.click(name);
        assert_eq!(scene.lines_around(name), ring, "{name} again");
        scene.click("other");
        assert_eq!(scene.lines_around(name), [], "{name}");
    }
}

/// The colours from 0.5 points outside of the only button in a white dialog to 2.5 inside, at the
/// middle of its left edge, while it has the focus.
fn edge_of(cx: &mut TestAppContext, view: serde_json::Value) -> [u32; 4] {
    let view = merged(view, json!({ "identifier": "go" }));
    let field = sized(json!(60), json!(60), view);
    let mut scene = Scene::settled(cx, modal_of(form(vec![list("vertical", vec![field])])));
    scene.press("a");
    let own = scene.at("go");
    [-0.5, 0.5, 1.5, 2.5].map(|inset| {
        let at = point(own.left() + px(inset), own.center().y);
        scene.color_at(at)
    })
}

/// The Web SDK positions these, and a browser paints what is positioned after the ring of the
/// button around it.
#[gpui::test]
fn a_layout_in_a_button_covers_the_inner_half_of_the_ring(cx: &mut TestAppContext) {
    const RED: u32 = 0xff0000;
    const RING: u32 = 0x101010;
    let red = || empty("#FF0000");
    let full = |view| vec![sized(json!("100%"), json!("100%"), view)];
    let boxed = |items: Vec<serde_json::Value>| {
        let place = json!({ "position": { "horizontal": "start", "vertical": "top" } });
        let items = items.into_iter().map(|it| merged(it, place.clone()));
        json!({ "type": "container", "items": items.collect::<Vec<_>>() })
    };
    let holding = |view| json!({ "type": "button_layout", "view": view });
    let stack = |kind: &str| {
        let shape = json!({ "type": "rectangle", "color": hex("#FF0000") });
        json!({ "type": kind, "items": [{ "type": "shape", "shape": shape }] })
    };
    let border = json!({ "border": { "stroke_width": 1, "stroke_color": hex("#336699") } });
    let layer = json!({ "backgrounds": [{ "type": "color", "color": hex("#336699") }] });
    let grid = json!({
        "type": "grid_layout", "config": { "columns": { "type": "fixed", "count": 1 } },
        "items": [sized(json!("100%"), json!(60), red())],
    });
    let scroll = json!({
        "type": "scroll_layout", "direction": "vertical",
        "view": list("vertical", vec![sized(json!("100%"), json!(60), red())]),
    });
    let toggle = json!({ "type": "basic_toggle_layout", "view": boxed(full(red())) });
    let on_layer = |view| merged(holding(view), layer.clone());
    for (name, view, shown) in [
        (
            "container",
            holding(boxed(full(red()))),
            [RING, RED, RED, RED],
        ),
        (
            "row",
            holding(list("horizontal", full(red()))),
            [RING, RED, RED, RED],
        ),
        ("grid", holding(grid), [RING, RED, RED, RED]),
        ("scroll", holding(scroll), [RING, RED, RED, RED]),
        (
            "controller",
            holding(with_state(boxed(full(red())))),
            [RING, RED, RED, RED],
        ),
        (
            "stack view",
            holding(stack("stack_image_view")),
            [RING, RED, RED, RED],
        ),
        (
            "stack button",
            stack("stack_image_button"),
            [RING, RED, RED, RED],
        ),
        ("toggle", toggle, [RING, RED, RED, RED]),
        (
            "on a layer",
            on_layer(boxed(full(red()))),
            [RING, RED, RED, RED],
        ),
        (
            "a layer only",
            on_layer(boxed(vec![])),
            [RING, RING, 0x336699, 0x336699],
        ),
        (
            "with a border",
            merged(holding(boxed(full(red()))), border),
            [0xffffff, RING, RED, RED],
        ),
        ("empty view", holding(red()), [RING, RING, RED, RED]),
    ] {
        assert_eq!(edge_of(&mut cx.clone(), view), shown, "{name}");
    }
}
