//! Where containers, rows and columns put their children, and what shows of them.

use gpui::{TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
#[cfg(windows)]
use crate::selection::in_real_fonts;
use crate::support::{Scene, layout};

const RED: u32 = 0xFF0000;
const BLUE: u32 = 0x0000FF;

/// `child` in the top left corner of a modal of 300 by 200 points.
fn placed(width: Value, height: Value, child: Value) -> Value {
    let size = json!({ "width": 300, "height": 200 });
    let start = json!({ "horizontal": "start", "vertical": "top" });
    let item = merged(sized(width, height, child), json!({ "position": start }));
    modal(json!({ "size": size }), json!({}), stack(vec![item]))
}

fn stack(items: Vec<Value>) -> Value {
    json!({ "type": "container", "items": items })
}

fn red(width: Value, height: Value) -> Value {
    sized(width, height, empty("#FF0000"))
}

fn blue(width: Value, height: Value) -> Value {
    sized(width, height, empty("#0000FF"))
}

/// What shows of the red and of the blue boxes.
fn seen(cx: &mut TestAppContext, scene: Value) -> [Vec<[f32; 4]>; 2] {
    let mut scene = Scene::settled(cx, layout(&scene));
    [RED, BLUE].map(|color| scene.boxes("panel", color))
}

#[gpui::test]
fn a_container_cuts_a_child_that_is_too_large(cx: &mut TestAppContext) {
    let stripes = |direction: &str, width: i32, height: i32| {
        let stripe = |view: fn(Value, Value) -> Value| view(json!(width), json!(height));
        list(direction, vec![stripe(red), stripe(blue), stripe(red)])
    };
    let wide = sized(json!(120), json!(20), stripes("horizontal", 40, 20));
    let wide = stack(vec![centered(wide)]);
    let [red, blue] = seen(cx, placed(json!(100), json!(20), wide));
    assert_eq!(red, [[0., 0., 40., 20.], [80., 0., 20., 20.]]);
    assert_eq!(
        blue,
        [[40., 0., 40., 20.]],
        "it starts where the box starts"
    );

    let high = sized(json!(50), json!(60), stripes("vertical", 50, 20));
    let high = stack(vec![centered(high)]);
    let [red, blue] = seen(cx, placed(json!(50), json!(40), high));
    assert_eq!(red, [[0., 0., 50., 10.], [0., 30., 50., 10.]]);
    assert_eq!(blue, [[0., 10., 50., 20.]], "it is in the middle");
}

/// As in a browser. Two pixels of the screen are one point here.
#[gpui::test]
fn an_edge_halfway_between_two_pixels_goes_right_and_down(cx: &mut TestAppContext) {
    let small = stack(vec![centered(red(json!(15.5), json!(15.5)))]);
    let [red_boxes, _] = seen(cx, placed(json!(100), json!(100), small));
    assert_eq!(red_boxes, [[42.5, 42.5, 15.5, 15.5]]);

    let size = json!({ "width": 299.5, "height": 199.5 });
    let mut scene = modal(json!({ "size": size }), json!({}), empty("#FF0000"));
    scene["presentation"]["default_placement"]["shade_color"] = hex("#0000FF");
    let mut scene = Scene::settled(cx, layout(&scene));
    scene.resize_window(1000., 800.);
    assert_eq!(scene.at("panel").origin, point(px(350.5), px(300.5)));
    let shade = scene.at("shade");
    assert_eq!(shade.origin, point(px(0.), px(0.)));
    assert_eq!(shade.size, gpui::size(px(1000.), px(800.)));
}

#[gpui::test]
fn a_row_or_column_cuts_what_does_not_fit(cx: &mut TestAppContext) {
    let row = list(
        "horizontal",
        vec![red(json!(150), json!(20)), blue(json!(150), json!(20))],
    );
    let [red_boxes, blue_boxes] = seen(cx, placed(json!(200), json!(20), row));
    assert_eq!(red_boxes, [[0., 0., 150., 20.]]);
    assert_eq!(blue_boxes, [[150., 0., 50., 20.]]);

    let column = list(
        "vertical",
        vec![red(json!(20), json!(30)), blue(json!(20), json!(30))],
    );
    let [red_boxes, blue_boxes] = seen(cx, placed(json!(20), json!(50), column));
    assert_eq!(red_boxes, [[0., 0., 20., 30.]]);
    assert_eq!(blue_boxes, [[0., 30., 20., 20.]]);
}

#[gpui::test]
fn a_button_does_not_react_where_it_is_cut_off(cx: &mut TestAppContext) {
    let close = button("close", json!({ "button_click": ["dismiss"] }));
    let row = list("horizontal", vec![sized(json!(150), json!(40), close)]);
    let mut scene = Scene::settled(cx, layout(&placed(json!(100), json!(40), row)));
    let corner = scene.at("panel").origin;
    scene.click_at(corner + point(px(120.), px(20.)));
    scene.wait(1.);
    assert!(!scene.is_dismissed());
    scene.click_at(corner + point(px(80.), px(20.)));
    scene.wait(1.);
    assert!(scene.is_dismissed());
}

#[gpui::test]
fn a_border_that_names_no_colour_is_black(cx: &mut TestAppContext) {
    let border = json!({ "stroke_width": 3 });
    let view = merged(empty("#FF0000"), json!({ "border": border }));
    let mut scene = placed(json!(40), json!(20), view);
    scene["presentation"]["default_placement"]["border"] = border;
    let mut scene = Scene::settled(cx, layout(&scene));
    for name in ["panel", "view"] {
        let on_the_line = scene.at(name).origin + point(px(1.5), px(1.5));
        assert_eq!(scene.color_at(on_the_line), 0x000000, "{name}");
    }
    let middle = scene.at("view").center();
    assert_eq!(scene.color_at(middle), RED);
}

/// The places are the ones that the Web SDK gives to the same boxes.
#[gpui::test]
fn a_negative_margin_pulls_a_view_over_the_edge(cx: &mut TestAppContext) {
    let mut place = |size: [Value; 2], [horizontal, vertical]: [&str; 2], margin: Value| {
        let [width, height] = size;
        let position = json!({ "horizontal": horizontal, "vertical": vertical });
        let item = merged(
            red(width, height),
            json!({ "position": position, "margin": margin }),
        );
        let [red, _] = seen(cx, placed(json!(100), json!(40), stack(vec![item])));
        red
    };
    let fixed = || [json!(40), json!(20)];
    let to_the_top_left = json!({ "top": -5, "start": -10 });
    assert_eq!(
        place(fixed(), ["start", "top"], to_the_top_left.clone()),
        [[0., 0., 30., 15.]]
    );
    assert_eq!(
        place(fixed(), ["center", "center"], to_the_top_left),
        [[25., 7.5, 40., 20.]]
    );
    let to_the_bottom_right = json!({ "bottom": -5, "end": -10 });
    assert_eq!(
        place(fixed(), ["end", "bottom"], to_the_bottom_right),
        [[70., 25., 30., 15.]]
    );
    let whole_width = [json!("100%"), json!(20)];
    let around = json!({ "top": -5, "bottom": 0, "start": 10, "end": -10 });
    assert_eq!(
        place(whole_width, ["center", "center"], around),
        [[10., 7.5, 90., 20.]],
        "a side that is a part of the parent only takes margins above 0"
    );
}

#[gpui::test]
fn a_negative_margin_pulls_a_view_over_the_one_before(cx: &mut TestAppContext) {
    const GREY: u32 = 0xCCCCCC;
    let closer = merged(
        blue(json!(20), json!(10)),
        json!({ "margin": { "start": -8, "top": -4 } }),
    );
    let mut boxes = |direction: &str| {
        let items = vec![red(json!(20), json!(10)), closer.clone()];
        let grey = json!({ "background_color": hex("#CCCCCC") });
        let both = merged(list(direction, items), grey);
        let scene = layout(&placed(json!("auto"), json!("auto"), both));
        let mut scene = Scene::settled(cx, scene);
        [GREY, RED, BLUE].map(|color| scene.boxes("panel", color))
    };
    assert_eq!(boxes("horizontal")[0], [[0., 0., 32., 10.]]);
    assert_eq!(boxes("horizontal")[2], [[12., 0., 20., 8.]]);
    assert_eq!(boxes("vertical")[0], [[0., 0., 20., 16.]]);
}

/// The Web SDK gives an icon a box of its own, which a browser starts on a whole pixel.
#[gpui::test]
fn an_icon_starts_on_a_whole_pixel(cx: &mut TestAppContext) {
    let mut start = |side: f64, scale: f64| {
        let color = hex("#FF0000");
        let icon = json!({ "type": "icon", "icon": "close", "color": color, "scale": scale });
        let item = json!({ "type": "icon", "icon": icon });
        let picture = json!({ "type": "stack_image_view", "items": [item] });
        let picture = placed(json!(side), json!(side), picture);
        let mut scene = Scene::settled(cx, layout(&picture));
        let start = scene.at("icon").origin - scene.at("panel").origin;
        [start.x, start.y].map(f32::from)
    };
    // Two pixels of the screen are one point here.
    assert_eq!(start(48., 0.4), [14.5; 2], "not 14.4");
    assert_eq!(start(49., 0.5), [12.5; 2], "not 12.25");
    assert_eq!(start(48., 0.5), [12.; 2]);
    assert_eq!(start(40., 1.5), [0., -10.]);
}

/// The places are the ones that the Web SDK gives to the same shapes.
#[gpui::test]
fn a_shape_lies_in_the_square_of_the_shorter_side(cx: &mut TestAppContext) {
    let mut drawn = |width: i32, height: i32, extra: Value| {
        let shape = json!({ "type": "rectangle", "color": hex("#FF0000") });
        let item = json!({ "type": "shape", "shape": merged(shape, extra) });
        let picture = json!({ "type": "stack_image_view", "items": [item] });
        let [red, _] = seen(cx, placed(json!(width), json!(height), picture));
        red
    };
    assert_eq!(drawn(60, 40, json!({})), [[10., 0., 40., 40.]]);
    assert_eq!(drawn(40, 60, json!({})), [[0., 10., 40., 40.]]);
    assert_eq!(
        drawn(60, 40, json!({ "aspect_ratio": 2 })),
        [[10., 10., 40., 20.]]
    );
    assert_eq!(
        drawn(60, 40, json!({ "aspect_ratio": 0.5 })),
        [[20., 0., 20., 40.]]
    );
    assert_eq!(
        drawn(60, 40, json!({ "scale": 0.5 })),
        [[20., 10., 20., 20.]]
    );
    assert_eq!(
        drawn(60, 40, json!({ "scale": 1.5 })),
        [[0., 0., 60., 40.]],
        "what sticks out of the box is cut off"
    );
    assert!(drawn(60, 40, json!({ "aspect_ratio": 0 })).is_empty());
}

#[gpui::test]
fn a_view_has_the_shadow_that_the_layout_names(cx: &mut TestAppContext) {
    let shadow = json!({ "selectors": [{ "shadow": { "box_shadow": {
        "color": hex("#0000FF"), "radius": 3, "blur_radius": 10, "offset_x": 1, "offset_y": 2,
    } } }] });
    let card = merged(
        empty("#FFFFFF"),
        json!({ "shadow": shadow, "border": { "radius": 6 } }),
    );
    let mut scene = Scene::settled(cx, layout(&placed(json!(100), json!(40), card)));
    let around = [-2., -1., 106., 46.];
    let radius = 6. + 3.;
    assert_eq!(scene.shadows("panel"), [(around, 5., radius, BLUE)]);
}

/// The places are the ones that the Web SDK gives to the same boxes.
#[gpui::test]
fn a_box_that_its_border_makes_larger_grows_to_the_bottom(cx: &mut TestAppContext) {
    let mut drawn = |width: i32, height: i32, stroke: i32| {
        let border = json!({ "stroke_width": stroke, "stroke_color": hex("#000000") });
        let card = |view: Value| merged(view, json!({ "border": border }));
        let after = blue(json!(10), json!(10));
        let column = list(
            "vertical",
            vec![
                merged(
                    sized(json!(width), json!(height), card(empty("#FF0000"))),
                    json!({ "position": { "horizontal": "start" }, "margin": { "top": 50 } }),
                ),
                after,
            ],
        );
        let [red, blue] = seen(cx, placed(json!(width), json!(200), column));
        (red[0], blue[0][1])
    };
    assert_eq!(drawn(40, 30, 8), ([0., 50., 40., 30.], 80.));
    assert_eq!(drawn(40, 30, 20), ([0., 50., 40., 40.], 80.));
    assert_eq!(drawn(60, 30, 20), ([0., 50., 60., 40.], 80.));
}

/// The Web SDK keeps 12 points around the words of a button whose height is a part.
#[gpui::test]
fn a_button_is_never_lower_than_the_room_around_its_words_and_its_border(cx: &mut TestAppContext) {
    for (stroke, high) in [(0, 24.), (3, 30.), (12, 48.)] {
        let button = json!({
            "type": "label_button", "identifier": "go",
            "background_color": hex("#FF0000"),
            "border": { "stroke_width": stroke, "stroke_color": hex("#FF0000") },
            "label": { "type": "label", "text": "Go", "text_appearance": {
                "font_size": 14, "color": hex("#000000"), "alignment": "center",
            } },
        });
        let mut scene = Scene::settled(cx, layout(&placed(json!(100), json!("9%"), button)));
        assert_eq!(scene.at("go").size.height, px(high), "a border of {stroke}");
    }
}

/// The Web SDK has two boxes with the fill of the button. The outer one keeps to its room, and has
/// rounder corners for its height than the inner one.
#[gpui::test]
fn the_box_around_a_button_that_is_too_high_shows_beside_its_corners(cx: &mut TestAppContext) {
    let button = json!({
        "type": "label_button", "identifier": "go",
        "background_color": hex("#FF0000"),
        "border": { "radius": 300 },
        "label": { "type": "label", "text": "Go", "text_appearance": {
            "font_size": 14, "color": hex("#000000"), "alignment": "center",
        } },
    });
    let margin = json!({ "margin": { "top": 3, "bottom": 3, "start": 3, "end": 3 } });
    let inside = merged(sized(json!("100%"), json!("100%"), button), margin);
    let framed = merged(
        stack(vec![centered(inside)]),
        json!({ "border": { "stroke_width": 5, "stroke_color": hex("#0000FF") } }),
    );
    let mut scene = Scene::settled(cx, layout(&placed(json!(80), json!(28), framed)));
    let at = scene.at("go");
    assert_eq!(at.size.height, px(24.), "its room is 12 high");
    // Inside a corner of 6 points, but not of 12.
    assert_eq!(scene.colors_at(at.origin + point(px(2.5), px(2.5))), [RED]);
    let corner = scene.colors_at(at.origin + point(px(0.5), px(0.5)));
    assert!(corner.is_empty(), "{corner:X?}");
}

/// Measured on the web: the box with the words stands out of the box that has the stated width.
#[gpui::test]
fn a_button_is_never_narrower_than_the_room_around_its_words(cx: &mut TestAppContext) {
    let button = json!({
        "type": "label_button", "identifier": "go",
        "background_color": hex("#FF0000"),
        "label": { "type": "label", "text": "Go", "text_appearance": {
            "font_size": 14, "color": hex("#000000"), "alignment": "center",
        } },
    });
    let button = centered(sized(json!("50%"), json!(30), button));
    let mut scene = Scene::settled(
        cx,
        layout(&placed(json!(43), json!(60), stack(vec![button]))),
    );
    assert_eq!(scene.at("go").size.width, px(24.));
}

/// GPUI's masks do not know the border of a box with round corners.
#[gpui::test]
fn a_border_that_leaves_no_room_hides_what_is_inside(cx: &mut TestAppContext) {
    let inner = json!({
        "background_color": hex("#0000FF"),
        "border": { "radius": 40, "stroke_width": 8, "stroke_color": hex("#0000FF") },
    });
    let outer = json!({
        "background_color": hex("#FF0000"),
        "border": {
            "stroke_width": 12, "radius": 24,
            "stroke_color": { "default": { "type": "hex", "hex": "#FF0000", "alpha": 0.8 } },
            "corner_radius": { "top_left": 0, "top_right": 50, "bottom_left": 0, "bottom_right": 30 },
        },
    });
    let margin = json!({ "margin": { "top": 3, "bottom": 3, "start": 3, "end": 3 } });
    let inner = merged(stack(vec![]), inner);
    let inner = merged(sized(json!("100%"), json!("100%"), inner), margin);
    let outer = merged(stack(vec![centered(inner)]), outer);
    let mut scene = Scene::settled(cx, layout(&placed(json!(24), json!(54), outer)));
    assert_eq!(scene.lines_in_sight(BLUE), [] as [[f32; 4]; 0]);
    assert_eq!(scene.boxes("panel", BLUE), [] as [[f32; 4]; 0]);
}

/// Two pixels of the screen are one point here.
#[cfg(windows)]
#[test]
fn words_keep_the_part_of_a_pixel_where_they_are() {
    let last_letter = |start: f64, top: f64| {
        let margin = json!({ "margin": { "top": top, "start": start } });
        let words = merged(sized(json!(80), json!(20), label("words")), margin);
        let start = json!({ "position": { "horizontal": "start", "vertical": "top" } });
        let words = stack(vec![merged(words, start)]);
        let mut letter = None;
        in_real_fonts(layout(&placed(json!(200), json!(100), words)), |scene| {
            letter = Some(scene.last_letter());
        });
        letter.unwrap()
    };
    let at = last_letter(10., 10.);
    let away = |start, top| last_letter(start, top) - at;
    assert_eq!(
        away(10.25, 10.),
        point(0., 0.),
        "half a pixel, to which it adds its own part"
    );
    assert_eq!(away(10.5, 10.), point(1., 0.));
    assert_eq!(
        away(10., 10.2),
        point(0., 1.),
        "the baseline is just below the middle of a pixel"
    );
    assert_eq!(away(10., 10.5), point(0., 1.));
}
