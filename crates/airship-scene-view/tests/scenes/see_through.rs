//! Boxes through which something shows. The colours are the ones that the Web SDK shows.

use gpui::{TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

/// A panel of 200 by 100 with `views` over each other, each of 100 by 60 in the upper left corner.
fn over_each_other(views: Vec<Value>) -> Value {
    let start = json!({ "position": { "horizontal": "start", "vertical": "top" } });
    let items = views.into_iter();
    let items = items.map(|it| merged(sized(json!(100), json!(60), it), start.clone()));
    let view = json!({ "type": "container", "items": items.collect::<Vec<_>>() });
    let size = json!({ "size": { "width": 200, "height": 100 } });
    modal(size, json!({}), view)
}

fn faint(value: &str) -> Value {
    json!({ "default": { "type": "hex", "hex": value, "alpha": 0.5 } })
}

fn bordered(view: Value, color: Value, radius: i32) -> Value {
    let border = json!({ "stroke_width": 8, "stroke_color": color, "radius": radius });
    merged(view, json!({ "border": border }))
}

fn off(view: Value) -> Value {
    merged(view, json!({ "enabled": ["pager_next"] }))
}

/// The same on the last page of a pager, where a button for the next one is off.
fn on_page(views: Vec<Value>) -> Value {
    let mut scene = over_each_other(views);
    let last = page("last", json!({ "view": scene["view"].take() }));
    scene["view"] = tour(json!({}), vec![last], vec![]);
    scene
}

#[gpui::test]
fn a_faint_border_lies_over_what_is_behind_the_box(cx: &mut TestAppContext) {
    for radius in [0, 10] {
        for view in [
            empty("#0000FF"),
            merged(
                label("words"),
                json!({ "background_color": hex("#0000FF") }),
            ),
            json!({ "type": "container", "items": [], "background_color": hex("#0000FF") }),
            json!({ "type": "button_layout", "identifier": "go", "background_color": hex("#0000FF"),
                "view": { "type": "empty_view" } }),
        ] {
            let case = format!("{} with a radius of {radius}", view["type"]);
            let view = bordered(view, faint("#FF0000"), radius);
            let mut cx = cx.clone();
            let mut scene = Scene::settled(&mut cx, layout(&over_each_other(vec![view])));
            let corner = scene.at("panel").origin;
            let mut color = |x: f32, y: f32| scene.color_at(corner + point(px(x), px(y)));
            assert_eq!(color(4., 30.), 0xFF8080, "the border of the {case}");
            assert_eq!(color(7.5, 30.), 0xFF8080, "its last pixel, {case}");
            assert_eq!(color(8.5, 30.), 0x0000FF, "the fill of the {case}");
            assert_eq!(color(50., 51.5), 0x0000FF, "its last row, {case}");
            assert_eq!(color(50., 52.5), 0xFF8080, "the lower border, {case}");
        }
    }
}

/// Its fill goes on below the border, as that of no other view.
#[gpui::test]
fn a_faint_border_of_a_label_button_lies_over_its_fill(cx: &mut TestAppContext) {
    for (fill, border, expected) in [
        (hex("#0000FF"), faint("#FF0000"), 0x800080),
        (faint("#0000FF"), faint("#FF0000"), 0xBF4080),
        (faint("#0000FF"), hex("#FF0000"), 0xFF0000),
    ] {
        let go = button("go", json!({ "background_color": fill }));
        let view = bordered(go, border, 10);
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, layout(&over_each_other(vec![view])));
        let at = scene.at("panel").origin + point(px(4.), px(30.));
        assert_eq!(scene.color_at(at), expected);
    }
}

/// The Web SDK paints it on two boxes, of which only the outer one lies below the border too.
#[gpui::test]
fn a_faint_fill_of_a_label_button_lies_there_twice_inside_of_its_border(cx: &mut TestAppContext) {
    let clear = json!({ "default": { "type": "hex", "hex": "#FF0000", "alpha": 0.0 } });
    let fill = json!({ "background_color": faint("#0000FF") });
    for (border, line) in [
        (faint("#FF0000"), 0xBF4080),
        (clear, 0x8080FF),
        (hex("#FF0000"), 0xFF0000),
    ] {
        for radius in [0, 10] {
            let view = bordered(button("go", fill.clone()), border.clone(), radius);
            let mut cx = cx.clone();
            let mut scene = Scene::settled(&mut cx, layout(&over_each_other(vec![view])));
            let corner = scene.at("panel").origin;
            let mut color = |x: f32| scene.color_at(corner + point(px(x), px(30.)));
            assert_eq!(color(4.), line, "{border} with a radius of {radius}");
            assert_eq!(
                color(12.),
                0x4040FF,
                "in {border} with a radius of {radius}"
            );
        }
    }
}

/// The Web SDK shows these colours, to one step of 255. The fill of such a button is only inside of its border.
#[gpui::test]
fn a_faint_border_of_a_label_button_that_is_off_lies_on_white(cx: &mut TestAppContext) {
    for (fill, inside) in [(hex("#524419"), 0xBDB8A8), (faint("#524419"), 0xDEDBD3)] {
        let go = button("go", json!({ "background_color": fill }));
        let go = off(bordered(go, faint("#C03050"), 0));
        let scene = on_page(vec![empty("#FFFFFF"), go]);
        let mut scene = Scene::settled(cx, layout(&scene));
        let corner = scene.at("go").origin;
        let mut color = |x: f32| scene.color_at(corner + point(px(x), px(30.)));
        assert_eq!(format!("{:06X}", color(4.)), "F3D8DE", "the border");
        assert_eq!(
            format!("{:06X}", color(12.)),
            format!("{inside:06X}"),
            "the fill"
        );
    }
}

/// GPUI's own boxes cannot be so round.
#[gpui::test]
fn a_faint_border_of_a_very_round_box_lies_over_what_is_behind(cx: &mut TestAppContext) {
    let mut view = bordered(empty("#0000FF"), faint("#FF0000"), 0);
    view["border"]["corner_radius"] =
        json!({ "top_left": 50, "top_right": 0, "bottom_right": 0, "bottom_left": 0 });
    let mut scene = Scene::settled(cx, layout(&over_each_other(vec![view])));
    let corner = scene.at("panel").origin;
    let mut colors = |x: f32, y: f32| scene.colors_at(corner + point(px(x), px(y)));
    let mut seen = [(96., 30.), (50., 30.), (18., 18.)].map(|(x, y)| colors(x, y));
    // The window behind the box is a box too.
    for seen in &mut seen {
        seen.retain(|it| [0xFF0000, 0x0000FF].contains(it));
    }
    assert_eq!(seen, [vec![0xFF0000], vec![0x0000FF], vec![0xFF0000]]);
}

/// So no line of what is behind shows between them, wherever the edge falls.
#[gpui::test]
fn an_opaque_border_lies_over_the_fill(cx: &mut TestAppContext) {
    let view = bordered(empty("#0000FF"), hex("#FF0000"), 10);
    let mut scene = Scene::settled(cx, layout(&over_each_other(vec![view])));
    assert_eq!(scene.boxes("panel", 0x0000FF), [[0., 0., 100., 60.]]);
}

/// Edge shows these colours.
#[gpui::test]
fn a_button_that_is_off_fades_as_one_picture(cx: &mut TestAppContext) {
    const TOGETHER: u32 = 0xFF8B56;
    let yellow = || empty("#FFE08A");
    let blue = |width: &str| {
        let blue = sized(json!(width), json!("100%"), empty("#0000FF"));
        let start = json!({ "position": { "horizontal": "start", "vertical": "top" } });
        json!({ "type": "container", "items": [merged(blue, start)] })
    };
    let see_through = json!({ "type": "empty_view", "background_color": faint("#FFE08A") });
    let round = bordered(yellow(), hex("#FFE08A"), 20);
    for (case, below, expected) in [
        ("a view", vec![yellow()], TOGETHER),
        ("a faint view", vec![blue("100%"), see_through], 0xB0457A),
        ("a layout", vec![blue("100%"), yellow()], TOGETHER),
        ("words", vec![yellow(), label("words")], TOGETHER),
        (
            "a view and half of one",
            vec![yellow(), blue("50%")],
            TOGETHER,
        ),
        ("round corners", vec![round], TOGETHER),
    ] {
        let red = sized(json!(20), json!(20), empty("#FF0000"));
        let end = json!({ "position": { "horizontal": "end", "vertical": "center" } });
        let go = off(json!({
            "type": "button_layout", "identifier": "go", "background_color": hex("#FFFFFF"),
            "view": { "type": "container", "items": [merged(red, end)] },
        }));
        let views = below.into_iter().chain([go]).collect();
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, layout(&on_page(views)));
        let corner = scene.at("go").origin;
        let shown = scene.color_at(corner + point(px(90.), px(30.)));
        assert_eq!(format!("{shown:06X}"), format!("{expected:06X}"), "{case}");
    }
}

/// In Edge a picture without see-through pixels hides the fill of its button, and both fade together
/// over the words below. The picture covers the right part of the button here.
#[gpui::test]
fn a_picture_hides_the_fill_of_a_button_that_is_off(cx: &mut TestAppContext) {
    let picture = json!({ "type": "media", "media_type": "image", "media_fit": "center_crop",
        "url": "https://example.com/a.png" });
    let end = json!({ "position": { "horizontal": "end", "vertical": "center" } });
    let picture = merged(sized(json!(40), json!(40), picture), end);
    for border in [
        json!({}),
        json!({ "stroke_width": 4, "stroke_color": hex("#FFFFFF"), "radius": 9 }),
    ] {
        let go = off(json!({
            "type": "button_layout", "identifier": "go", "background_color": hex("#FFFFFF"),
            "border": border,
            "view": { "type": "container", "items": [picture.clone()] },
        }));
        let below = vec![empty("#FFE08A"), label("words"), go];
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, layout(&on_page(below)));
        let corner = scene.at("go").origin;
        let at = |x: f32, y: f32| corner + point(px(x), px(y));
        assert!(scene.shows_picture_at(at(75., 30.)));
        let shown = [at(20., 50.), at(75., 5.), at(75., 30.)].map(|at| scene.color_at(at));
        assert_eq!(
            shown.map(|it| format!("{it:06X}")),
            ["FFECB6", "FFECB6", "FFE08A"],
            "{border}"
        );
    }
}

/// The button has the colour behind it from another view.
#[gpui::test]
fn the_border_of_a_button_that_is_off_lies_over_what_is_behind(cx: &mut TestAppContext) {
    let go = button("go", json!({ "background_color": hex("#336699") }));
    let go = off(bordered(go, hex("#CC3333"), 0));
    let scene = on_page(vec![empty("#FFE08A"), go]);
    let mut scene = Scene::settled(cx, layout(&scene));
    let corner = scene.at("go").origin;
    let mut color = |x: f32, y: f32| scene.color_at(corner + point(px(x), px(y)));
    assert_eq!(color(4., 30.), 0xEC9E69, "the border");
    assert_eq!(color(12., 30.), 0xB1B290, "the fill");
}

#[gpui::test]
fn a_shadow_shows_only_around_its_box(cx: &mut TestAppContext) {
    let shadow = json!({ "shadow": { "selectors": [{ "shadow": { "box_shadow": {
        "color": hex("#000000"), "radius": 4, "blur_radius": 0, "offset_x": 0, "offset_y": 0,
    } } }] } });
    let bare = json!({ "type": "empty_view" });
    let grey = button("go", json!({ "background_color": hex("#CCCCCC") }));
    let faint_fill = merged(
        bare.clone(),
        json!({ "background_color": faint("#0000FF") }),
    );
    for (case, view) in [
        ("no fill", bare.clone()),
        ("round, no fill", bordered(bare.clone(), hex("#FF0000"), 20)),
        ("a faint fill", faint_fill),
        (
            "a faint border",
            bordered(empty("#0000FF"), faint("#FF0000"), 20),
        ),
        ("a button that is off", off(grey)),
    ] {
        let view = merged(view, shadow.clone());
        let mut cx = cx.clone();
        let scene = on_page(vec![bare.clone(), view]);
        let mut scene = Scene::settled(&mut cx, layout(&scene));
        let corner = scene.at("panel").origin;
        // The shadow of a round box is a path.
        let mut shows = |x: f32, y: f32| {
            let at = corner + point(px(x), px(y));
            let paths = scene.paths_at(at).into_iter();
            scene.shadows_at(at) + paths.filter(|color| *color == 0x000000).count()
        };
        assert_eq!(shows(102., 30.), 1, "beside {case}");
        assert_eq!(shows(50., 62.), 1, "below {case}");
        assert_eq!(shows(50., 30.), 0, "in the middle of {case}");
        assert_eq!(shows(0.5, 30.), 0, "at the edge of {case}");
        if case.contains("round") {
            assert_eq!(shows(95.5, 55.5), 1, "in the corner of {case}");
        }
    }
}

/// In Edge the child ends at the round inside of the border, and the corner has the colour of the
/// border alone.
#[gpui::test]
fn what_a_box_holds_does_not_show_under_its_faint_round_border(cx: &mut TestAppContext) {
    for (border, radius, below_border, inside) in [
        (faint("#FF0000"), 20, 0xFF8080, 0x0000FF),
        (faint("#FF0000"), 0, 0x0000FF, 0x0000FF),
        (hex("#FF0000"), 20, 0xFF0000, 0x0000FF),
    ] {
        let child = sized(json!("100%"), json!("100%"), empty("#0000FF"));
        let center = json!({ "position": { "horizontal": "center", "vertical": "center" } });
        let holder = json!({ "type": "container", "items": [merged(child, center)] });
        let case = format!("{border} with a radius of {radius}");
        let mut cx = cx.clone();
        let scene = over_each_other(vec![bordered(holder, border, radius)]);
        let mut scene = Scene::settled(&mut cx, layout(&scene));
        let corner = scene.at("panel").origin;
        let mut color = |x: f32, y: f32| scene.color_at(corner + point(px(x), px(y)));
        assert_eq!(color(9.5, 9.5), below_border, "the corner of {case}");
        assert_eq!(color(90.5, 50.5), below_border, "the other one of {case}");
        assert_eq!(color(14.5, 14.5), inside, "inside of {case}");
        assert_eq!(color(50.5, 8.5), inside, "at the straight edge of {case}");
    }
}

/// One such shadow is up to 24 paths over each other. A round box around it adds none, however many
/// rows of pixels its corners take.
#[gpui::test]
fn a_round_box_around_a_soft_shadow_adds_no_paths(cx: &mut TestAppContext) {
    let shadow = json!({ "shadow": { "selectors": [{ "shadow": { "box_shadow": {
        "color": hex("#000000"), "radius": 2, "blur_radius": 8, "offset_x": 0, "offset_y": 3,
    } } }] } });
    let paths = |radius: i32, has_shadow: bool| {
        let mut card = bordered(empty("#CCCCCC"), faint("#FF0000"), 0);
        // GPUI draws no blur with corners that differ so much.
        card["border"]["corner_radius"] =
            json!({ "top_left": 4, "top_right": 4, "bottom_left": 4, "bottom_right": 40 });
        if has_shadow {
            card = merged(card, shadow.clone());
        }
        let mut scene = over_each_other(vec![card]);
        scene["view"]["items"][0]["margin"] = json!({ "start": 8, "top": 8 });
        scene["view"]["border"] = json!({ "radius": radius });
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, layout(&scene));
        let corner = scene.at("panel").origin;
        let mut is_black = |x: f32, y: f32| {
            let paths = scene.paths_at(corner + point(px(x), px(y)));
            paths.contains(&0x000000)
        };
        assert_eq!(is_black(58., 71.), has_shadow, "below the box");
        assert_eq!(
            is_black(3., 10.),
            has_shadow && radius == 0,
            "outside of {radius}"
        );
        scene.paths()
    };
    let of_shadow = |radius| paths(radius, true) - paths(radius, false);
    let alone = of_shadow(0);
    assert!((15..=24).contains(&alone), "{alone}");
    for radius in [24, 36, 50] {
        assert!(of_shadow(radius) <= alone, "in corners of {radius}");
    }
}

/// The outer box of the Web SDK keeps to the height that the layout states. The inner one, with the
/// border, grows with its words. In Edge the fill of the first button is there twice only down to
/// the stated height, and the upper box shows outside of the round border.
#[gpui::test]
fn a_label_button_that_grows_has_an_outer_box_of_the_stated_height(cx: &mut TestAppContext) {
    let faint_fill = json!({ "background_color": faint("#0000FF") });
    let clear = json!({ "default": { "type": "hex", "hex": "#FF0000", "alpha": 0.0 } });
    for (height, colors) in [
        // The left border and the inside, in the upper part and below it.
        (json!("10%"), [0x8080FF, 0x4040FF, 0xFFFFFF, 0x8080FF]),
        (json!(60), [0x8080FF, 0x4040FF, 0x8080FF, 0x4040FF]),
    ] {
        let mut go = bordered(button("go", faint_fill.clone()), clear.clone(), 0);
        go["border"]["stroke_width"] = json!(4);
        go["label"]["text_appearance"]["font_size"] = json!(24);
        let mut scene = over_each_other(vec![go]);
        scene["view"]["items"][0]["size"] = json!({ "width": "50%", "height": height });
        scene["view"]["background_color"] = hex("#FFFFFF");
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, layout(&scene));
        let bounds = scene.at("go");
        let mut color = |x: f32, y: f32| scene.color_at(bounds.origin + point(px(x), px(y)));
        let shown = [
            color(2., 7.),
            color(90., 7.),
            color(2., 15.),
            color(90., 15.),
        ];
        assert_eq!(shown, colors, "{height}");
    }
}

/// The outer box has the same radius, which its low height makes smaller. So the fill shows outside
/// of the round corners of the border.
#[gpui::test]
fn the_low_outer_box_shows_beside_the_round_corners_of_a_label_button(cx: &mut TestAppContext) {
    let fill = json!({ "background_color": faint("#0000FF") });
    for (height, beside) in [(json!("10%"), 0x8080FF), (json!(60), 0xFFFFFF)] {
        let mut go = bordered(button("go", fill.clone()), hex("#FF0000"), 20);
        go["border"]["stroke_width"] = json!(4);
        go["label"]["text_appearance"]["font_size"] = json!(24);
        let mut scene = over_each_other(vec![go]);
        scene["view"]["items"][0]["size"] = json!({ "width": "50%", "height": height });
        scene["view"]["background_color"] = hex("#FFFFFF");
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, layout(&scene));
        let corner = scene.at("go").origin;
        let mut color = |x: f32, y: f32| scene.color_at(corner + point(px(x), px(y)));
        assert_eq!(color(2.5, 5.), beside, "{height}");
        assert_eq!(color(0.5, 11.), 0xFFFFFF, "below the outer box, {height}");
    }
}

/// Only the outer box is white then, so only the stated height of the button.
#[gpui::test]
fn a_label_button_that_is_off_is_white_down_to_its_stated_height(cx: &mut TestAppContext) {
    let clear = json!({ "default": { "type": "hex", "hex": "#FF0000", "alpha": 0.0 } });
    let fill = json!({ "background_color": faint("#0000FF") });
    let mut go = off(bordered(button("go", fill), clear, 0));
    go["border"]["stroke_width"] = json!(4);
    go["label"]["text_appearance"]["font_size"] = json!(24);
    let mut scene = over_each_other(vec![go]);
    scene["view"]["items"][0]["size"] = json!({ "width": "50%", "height": "10%" });
    scene["view"]["background_color"] = hex("#FF0000");
    // It is off on the last page.
    let last = page("last", json!({ "view": scene["view"].take() }));
    scene["view"] = tour(json!({}), vec![last], vec![]);
    let mut scene = Scene::settled(cx, layout(&scene));
    let corner = scene.at("go").origin;
    let mut color = |x: f32, y: f32| scene.color_at(corner + point(px(x), px(y)));
    let shown = [
        color(2., 7.),
        color(90., 7.),
        color(2., 15.),
        color(90., 15.),
    ];
    assert_eq!(shown, [0xFF6161, 0xCF3061, 0xFF0000, 0xCF0030]);
}

/// In Edge the inner box hides the outer one before both fade together. So the stated height does not
/// show, also where there are several colours behind the button or a button around it is off too.
#[gpui::test]
fn the_white_box_of_an_opaque_label_button_that_is_off_does_not_show(cx: &mut TestAppContext) {
    let start = json!({ "position": { "horizontal": "start", "vertical": "top" } });
    for border in [
        json!({}),
        json!({ "stroke_width": 4, "stroke_color": hex("#0000FF") }),
    ] {
        let mut go = off(button("go", json!({ "background_color": hex("#0000FF") })));
        go["border"] = border.clone();
        go["label"]["text_appearance"]["font_size"] = json!(24);
        let low = |view: Value| merged(sized(json!("100%"), json!("10%"), view), start.clone());
        let around = off(json!({
            "type": "button_layout", "identifier": "around", "background_color": hex("#FFE08A"),
            "view": { "type": "container", "items": [low(go.clone())] },
        }));
        let half = sized(json!("50%"), json!("100%"), empty("#FF0000"));
        let half = json!({ "type": "container", "items": [merged(half, start.clone())] });
        let alone = json!({ "type": "container", "items": [low(go)] });
        for (case, views) in [
            ("over two colours", vec![empty("#FFE08A"), half, alone]),
            ("in a button that is off", vec![around]),
        ] {
            let mut cx = cx.clone();
            let mut scene = Scene::settled(&mut cx, layout(&on_page(views)));
            let bounds = scene.at("go");
            assert!(bounds.size.height > px(18.), "it grows {case}");
            let mut color = |y: f32| scene.color_at(bounds.origin + point(px(90.), px(y)));
            // The outer box is 6 high, or 10 to 14 with the padding or the border.
            let (upper, lower) = (color(5.), color(16.));
            assert_eq!(
                format!("{upper:06X}"),
                format!("{lower:06X}"),
                "{case}, {border}"
            );
        }
    }
}

/// The box is 60 high. Edge draws a shadow with a spread of -29 and none from -30 on, blurred or not.
#[gpui::test]
fn a_shadow_is_gone_once_its_spread_takes_half_of_a_side(cx: &mut TestAppContext) {
    for (spread, blur, radius, expected) in [
        (-29, 0, 0, 1),
        (-29, 8, 0, 1),
        (-30, 0, 0, 0),
        (-30, 8, 0, 0),
        (-30, 8, 20, 0),
        (-34, 8, 0, 0),
        (-60, 8, 20, 0),
    ] {
        let shadow = json!({ "shadow": { "selectors": [{ "shadow": { "box_shadow": {
            "color": hex("#000000"), "radius": spread, "blur_radius": blur,
            "offset_x": 0, "offset_y": 40,
        } } }] } });
        let view = bordered(empty("#CCCCCC"), hex("#CCCCCC"), radius);
        let mut cx = cx.clone();
        let scene = over_each_other(vec![merged(view, shadow)]);
        let mut scene = Scene::settled(&mut cx, layout(&scene));
        let at = scene.at("panel").origin + point(px(50.), px(70.));
        let paths = scene.paths_at(at).into_iter();
        let shown = scene.shadows_at(at) + paths.filter(|color| *color == 0x000000).count();
        assert_eq!(
            shown, expected,
            "{spread} with a blur of {blur} and corners of {radius}"
        );
    }
}
