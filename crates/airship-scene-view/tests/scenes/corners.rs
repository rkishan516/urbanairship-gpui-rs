//! Round corners cut what is inside them, also while it moves.

use airship_layout::environment::LayoutDirection;
use airship_layout::model::AirshipLayout;
use gpui::{Background, TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{BROWSER_RING, Host, Scene, layout};

const RED: &str = "#FF0000";
const BLUE: &str = "#0000FF";

/// A white modal of 300 by 200 points with corners of 20 points.
fn rounded(view: Value) -> AirshipLayout {
    let placement = json!({
        "size": { "width": 300, "height": 200 }, "border": { "radius": 20 },
        "background_color": hex("#FFFFFF"),
    });
    layout(&modal(placement, json!({}), view))
}

/// The colour that shows `x` and `y` points from the top left of the panel.
fn seen(scene: &mut Scene, x: f32, y: f32) -> &'static str {
    let at = scene.at("panel").origin + point(px(x), px(y));
    let fill = scene.fill_at(at);
    if fill == Some(Background::from(gpui::rgb(0xFF0000))) {
        "red"
    } else if fill == Some(Background::from(gpui::rgb(0x0000FF))) {
        "blue"
    } else {
        "other"
    }
}

/// The colour `inset` points inside each corner of the panel, clockwise from
/// the top left. The arc of a corner passes 5.9 points from it.
fn in_corners(scene: &mut Scene, inset: f32) -> [&'static str; 4] {
    let far = (300. - inset, 200. - inset);
    [(inset, inset), (far.0, inset), far, (inset, far.1)].map(|(x, y)| seen(scene, x, y))
}

#[gpui::test]
fn what_scrolls_is_cut_by_round_corners(cx: &mut TestAppContext) {
    let tall = list(
        "vertical",
        vec![sized(json!("100%"), json!(600), empty(RED))],
    );
    let view = json!({ "type": "scroll_layout", "direction": "vertical", "view": tall });
    let mut scene = Scene::open(cx, rounded(view));
    scene.wait(0.5);
    // The scroll bar lies in the corners on the right.
    let beside_the_bar = ["red", "other", "other", "red"];
    assert_eq!(in_corners(&mut scene, 10.), beside_the_bar);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "at rest");
    let middle = scene.at("panel").center();
    scene.wheel(middle, point(px(0.), px(-50.)));
    assert_eq!(in_corners(&mut scene, 10.), beside_the_bar);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "on its way");
}

/// The bar is narrower than two corners. The arc passes 5.9 points from a corner.
#[gpui::test]
fn a_scroll_bar_is_cut_by_round_corners(cx: &mut TestAppContext) {
    let tall = list(
        "vertical",
        vec![sized(json!("100%"), json!(600), empty(RED))],
    );
    let view = json!({ "type": "scroll_layout", "direction": "vertical", "view": tall });
    let mut scene = Scene::settled(cx, rounded(view));
    let corner = scene.at("scrollbar").top_right();
    let track = Some(Background::from(gpui::rgb(0xFCFCFC)));
    let mut is_track = |inset: f32| scene.fill_at(corner + point(px(-inset), px(inset))) == track;
    assert_eq!([4., 7.].map(&mut is_track), [false, true]);
}

#[gpui::test]
fn pages_that_slide_are_cut_by_round_corners(cx: &mut TestAppContext) {
    let page = |name: &str, color: &str| json!({ "identifier": name, "view": empty(color) });
    let pages = vec![page("one", RED), page("two", BLUE)];
    let mut scene = Scene::open(cx, rounded(tour(json!({}), pages, vec![])));
    scene.wait(0.5);
    assert_eq!(in_corners(&mut scene, 10.), ["red"; 4]);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "at rest");

    let middle = scene.at("panel").center();
    scene.start_drag(middle, point(px(-100.), px(0.)));
    assert_eq!(in_corners(&mut scene, 10.), ["red", "blue", "blue", "red"]);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "on their way");
    let beside = [(199., 1.), (201., 1.), (199., 199.), (201., 199.)];
    assert_eq!(
        beside.map(|(x, y)| seen(&mut scene, x, y)),
        ["red", "blue", "red", "blue"],
        "the pages meet with square corners"
    );

    scene.release(middle + point(px(-100.), px(0.)));
    scene.wait(0.1);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "while it slides");
    scene.wait(0.5);
    assert_eq!(in_corners(&mut scene, 10.), ["blue"; 4]);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "at rest again");
}

#[gpui::test]
fn a_button_that_is_off_is_cut_by_round_corners(cx: &mut TestAppContext) {
    let go = button("go", json!({ "enabled": ["pager_next"] }));
    let items = vec![
        sized(json!("100%"), json!(60), go),
        sized(json!("100%"), json!(600), empty(BLUE)),
    ];
    let view = json!({
        "type": "scroll_layout", "direction": "vertical", "background_color": hex("#FFFF00"),
        "view": list("vertical", items),
    });
    let pages = vec![page("last", json!({ "view": view }))];
    let mut scene = Scene::settled(cx, rounded(tour(json!({}), pages, vec![])));
    let panel = scene.at("panel");
    scene.wheel(panel.center(), point(px(0.), px(-30.)));
    let mut color = |inset: f32| scene.color_at(panel.origin + point(px(inset), px(inset)));
    assert_eq!(color(10.), 0xFFFF61, "the pale button");
    assert_eq!(color(2.), 0xFFFFFF, "the window");
}

#[gpui::test]
fn an_item_is_round_where_it_reaches_a_corner_of_its_container(cx: &mut TestAppContext) {
    let item = |size: [Value; 2], (horizontal, vertical): (&str, &str)| {
        json!({
            "position": { "horizontal": horizontal, "vertical": vertical },
            "size": { "width": size[0], "height": size[1] }, "view": empty(RED),
        })
    };
    let (all, some) = (json!("100%"), json!(80));
    let clockwise =
        |size: [&Value; 2], place, round: [bool; 4]| (item(size.map(Value::clone), place), round);
    for (item, round) in [
        clockwise([&all, &all], ("center", "center"), [true; 4]),
        clockwise([&all, &some], ("center", "top"), [true, true, false, false]),
        clockwise([&some, &all], ("end", "center"), [false, true, true, false]),
        clockwise(
            [&some, &some],
            ("start", "bottom"),
            [false, false, false, true],
        ),
        clockwise([&some, &some], ("center", "center"), [false; 4]),
    ] {
        let mut cx = cx.clone();
        let view = json!({ "type": "container", "items": [item] });
        let mut scene = Scene::settled(&mut cx, rounded(view));
        let [left, top, width, height] = scene.boxes("panel", 0xFF0000)[0];
        let (right, bottom) = (left + width, top + height);
        let corners = [(left, top), (right, top), (right, bottom), (left, bottom)];
        let inward = [(2., 2.), (-2., 2.), (-2., -2.), (2., -2.)];
        let mut is_round = [false; 4];
        for (at, is_round) in is_round.iter_mut().enumerate() {
            let ((x, y), (by_x, by_y)) = (corners[at], inward[at]);
            *is_round = seen(&mut scene, x + by_x, y + by_y) != "red";
        }
        assert_eq!(is_round, round, "{item}");
    }
}

/// The bar of 15 points has the round corners on its side.
#[gpui::test]
fn what_scrolls_is_square_beside_its_bar(cx: &mut TestAppContext) {
    // The corners of the content, clockwise from the top left.
    for (direction, way, round) in [
        (
            "vertical",
            LayoutDirection::LeftToRight,
            [true, false, false, true],
        ),
        (
            "vertical",
            LayoutDirection::RightToLeft,
            [false, true, true, false],
        ),
        (
            "horizontal",
            LayoutDirection::LeftToRight,
            [true, true, false, false],
        ),
    ] {
        let is_vertical = direction == "vertical";
        let (width, height) = if is_vertical {
            (json!("100%"), json!(600))
        } else {
            (json!(900), json!("100%"))
        };
        let long = list(direction, vec![sized(width, height, empty(RED))]);
        let view = json!({ "type": "scroll_layout", "direction": direction, "view": long });
        let mut cx = cx.clone();
        let mut scene = Scene::with(&mut cx, rounded(view), Host::default(), move |options| {
            options.environment.direction = way;
        });
        scene.wait(0.5);
        let is_rtl = way == LayoutDirection::RightToLeft;
        let left = if is_vertical && is_rtl { 15. } else { 0. };
        let right = if is_vertical && !is_rtl { 285. } else { 300. };
        let bottom = if is_vertical { 200. } else { 185. };
        let corners = [
            (left + 2., 2.),
            (right - 2., 2.),
            (right - 2., bottom - 2.),
            (left + 2., bottom - 2.),
        ];
        let is_round = corners.map(|(x, y)| seen(&mut scene, x, y) != "red");
        assert_eq!(is_round, round, "{direction} {way:?}");
    }
}

const NONE: [u32; 0] = [];

/// A green box of 300 by 46 points with a blue border of 2, in a white modal of 300 by 200. The
/// corners are clockwise from the top left.
fn odd(corners: [i32; 4], view: Value) -> AirshipLayout {
    let [top_left, top_right, bottom_right, bottom_left] = corners;
    let look = json!({
        "background_color": hex("#00FF00"),
        "border": {
            "stroke_width": 2, "stroke_color": hex(BLUE),
            "corner_radius": {
                "top_left": top_left, "top_right": top_right,
                "bottom_right": bottom_right, "bottom_left": bottom_left,
            },
        },
    });
    let start = json!({ "horizontal": "start", "vertical": "top" });
    let child = sized(json!(300), json!(46), merged(view, look));
    let child = merged(child, json!({ "position": start }));
    let size = json!({ "size": { "width": 300, "height": 200 } });
    let around = json!({ "type": "container", "items": [child] });
    layout(&modal(size, json!({}), around))
}

/// The arc of 40 points passes 11.7 points from the corner, one of 23 only 6.7 points.
#[gpui::test]
fn corners_at_one_side_can_be_rounder_than_half_of_the_box(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, odd([40, 40, 0, 0], empty("#00FF00")));
    let panel = scene.at("panel").origin;
    let mut painted = |x: f32, y: f32| scene.paths_at(panel + point(px(x), px(y)));
    assert_eq!(painted(10.5, 10.5), NONE, "outside the arc");
    assert_eq!(painted(289.5, 10.5), NONE);
    assert_eq!(painted(12.5, 12.5), [0x00FF00, 0x0000FF], "the border");
    assert_eq!(painted(287.5, 12.5), [0x00FF00, 0x0000FF]);
    assert_eq!(painted(15.5, 15.5), [0x00FF00], "inside the border");
    assert_eq!(painted(150.5, 1.), [0x00FF00, 0x0000FF]);
    assert_eq!(painted(1., 45.), [0x00FF00, 0x0000FF], "square below");
    assert_eq!(painted(4., 42.), [0x00FF00]);
    assert_eq!(painted(150.5, 47.), NONE);
}

#[gpui::test]
fn corners_that_do_not_fit_get_less_round_together(cx: &mut TestAppContext) {
    // The left side has room for 46 of 60 points: 40 becomes 30.7 and 20 becomes 15.3.
    let mut scene = Scene::settled(cx, odd([40, 0, 0, 20], empty("#00FF00")));
    let panel = scene.at("panel").origin;
    let mut is_painted = |x: f32, y: f32| !scene.paths_at(panel + point(px(x), px(y))).is_empty();
    assert_eq!([8.5, 9.5].map(|at| is_painted(at, at)), [false, true]);
    assert_eq!([4., 5.].map(|at| is_painted(at, 46. - at)), [false, true]);
}

#[gpui::test]
fn a_very_round_box_cuts_what_it_holds_and_takes_no_press_outside(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, odd([40, 40, 0, 0], boxed(empty(RED))));
    let panel = scene.at("panel").origin;
    let at = |inset: f32| panel + point(px(inset), px(inset));
    assert_eq!(scene.paths_at(at(10.5)), NONE);
    assert_eq!(scene.paths_at(at(16.5)), [0x00FF00, 0xFF0000]);

    let mut scene = Scene::settled(cx, odd([40, 40, 0, 0], button("go", json!({}))));
    scene.reports();
    scene.click_at(at(9.));
    assert_eq!(taps(&mut scene), 0, "outside the arc");
    scene.click_at(at(16.));
    assert_eq!(taps(&mut scene), 1);
}

/// How often a button was pressed since the last call.
fn taps(scene: &mut Scene<'_>) -> usize {
    let reports = scene.reports().into_iter();
    reports.filter(|it| it[0] == "in_app_button_tap").count()
}

/// GPUI cannot make a shadow or a picture so round.
#[gpui::test]
fn the_shadow_and_the_picture_of_a_very_round_box_have_its_corners(cx: &mut TestAppContext) {
    let shadow = json!({ "selectors": [{ "shadow": { "box_shadow": {
        "color": hex("#FF0000"), "radius": 0, "blur_radius": 8, "offset_x": 0, "offset_y": 0,
    } } }] });
    let picture = json!({
        "type": "media", "media_type": "image", "media_fit": "center_crop",
        "url": "https://example.com/a.png",
    });
    let fill = sized(json!("100%"), json!("100%"), picture);
    let view = json!({ "type": "container", "items": [centered(fill)], "shadow": shadow });
    let mut scene = Scene::settled(cx, odd([40, 40, 0, 0], view));
    let panel = scene.at("panel").origin;
    let at = |inset: f32| panel + point(px(inset), px(inset));
    let mut layers = |inset: f32| {
        let colors = scene.paths_at(at(inset));
        colors.into_iter().filter(|it| *it == 0xFF0000).count()
    };
    assert_eq!(layers(1.5), 0, "too far from the arc");
    assert!((1..5).contains(&layers(7.)), "it fades out");
    assert!(layers(11.) > layers(9.));
    assert_eq!(scene.shadows("panel"), []);

    assert_eq!(
        [10., 14.].map(|inset| scene.shows_picture_at(at(inset))),
        [false, true]
    );
}

/// The arc of 20 points starts 16 points from the corner in the first row of pixels.
#[gpui::test]
fn the_mark_of_a_square_view_is_cut_by_the_round_corners_around_it(cx: &mut TestAppContext) {
    let tour = json!({ "type": "pager_controller", "identifier": "tour", "view": empty(RED) });
    let mut scene = Scene::settled(cx, rounded(tour));
    scene.press("tab");
    assert_eq!(scene.lines_around("controller"), BROWSER_RING);
    let panel = scene.at("panel").origin;
    let mut marks = |x: f32, y: f32| scene.shows_line_at(panel + point(px(x), px(y)));
    assert_eq!(
        [10.5, 20.5, 279.5, 289.5].map(|x| marks(x, 0.5)),
        [false, true, true, false]
    );
    assert_eq!(
        [10.5, 20.5, 179.5, 189.5].map(|y| marks(0.5, y)),
        [false, true, true, false]
    );
}

/// The item begins 10 points beside a corner of 40 points of its container. At a height of 10.5
/// the arc passes 13 points from the side, and at a height of 1.5 it is 29.2 points.
#[gpui::test]
fn a_box_beside_a_corner_is_cut_at_the_outline_only(cx: &mut TestAppContext) {
    const FILL: u32 = 0xFF0000;
    const LINE: u32 = 0x0000FF;
    const PAGE: u32 = 0xFFFFFF;
    let line = json!({ "stroke_width": 4, "stroke_color": hex(BLUE) });
    let round = merged(line.clone(), json!({ "radius": 6 }));
    for (look, edge) in [
        (json!({}), FILL),
        (json!({ "border": line }), LINE),
        (json!({ "border": round }), LINE),
    ] {
        let mut cx = cx.clone();
        let item = json!({
            "position": { "horizontal": "center", "vertical": "top" },
            "size": { "width": 280, "height": 100 }, "view": merged(empty(RED), look),
        });
        let around = json!({ "type": "container", "items": [item], "border": { "radius": 40 } });
        let start = json!({ "horizontal": "start", "vertical": "top" });
        let around = sized(json!(300), json!(200), around);
        let around = merged(around, json!({ "position": start }));
        let size = json!({ "size": { "width": 300, "height": 200 } });
        let page = json!({ "type": "container", "items": [around] });
        let mut scene = Scene::settled(&mut cx, layout(&modal(size, json!({}), page)));
        let panel = scene.at("panel").origin;
        let mut colors = |places: [(f32, f32); 4]| {
            places.map(|(x, y)| scene.color_at(panel + point(px(x), px(y))))
        };
        let beside = [(11.5, 10.5), (13.5, 10.5), (15.5, 10.5), (284.5, 10.5)];
        assert_eq!(colors(beside), [PAGE, edge, FILL, FILL], "{edge:x}");
        let above = [(27.5, 1.5), (31.5, 1.5), (268.5, 1.5), (272.5, 1.5)];
        assert_eq!(colors(above), [PAGE, edge, edge, PAGE], "{edge:x}");
    }
}

/// `item` in a box of 300 by 200 points with corners of 40 points on a white page.
fn in_rounder_box(item: Value) -> AirshipLayout {
    let around = json!({ "type": "container", "items": [item], "border": { "radius": 40 } });
    let size = json!({ "size": { "width": 300, "height": 200 } });
    let page = centered(sized(json!(300), json!(200), around));
    let page = json!({ "type": "container", "items": [page] });
    layout(&modal(size, json!({}), page))
}

/// The arc of 40 points passes 11.7 points from the corner. The inside of the item begins at 15, and
/// its own arc of 5 points passes 16.5 points from the corner.
#[gpui::test]
fn a_thick_border_keeps_its_own_inside_in_a_rounder_box(cx: &mut TestAppContext) {
    let line = json!({ "radius": 20, "stroke_width": 15, "stroke_color": hex(BLUE) });
    let item = merged(empty(RED), json!({ "border": line.clone() }));
    let item = centered(sized(json!("100%"), json!("100%"), item));
    let mut other = cx.clone();
    let mut scene = Scene::settled(&mut other, in_rounder_box(item));
    let panel = scene.at("panel").origin;
    let colors = [10., 13., 15.5, 18.].map(|at| scene.color_at(panel + point(px(at), px(at))));
    assert_eq!(colors, [0xFFFFFF, 0x0000FF, 0x0000FF, 0xFF0000]);

    let picture = json!({
        "type": "media", "media_type": "image", "media_fit": "center_crop",
        "url": "https://example.com/a.png",
    });
    let items = json!([centered(sized(json!("100%"), json!("100%"), picture))]);
    let holder = json!({ "type": "container", "border": line, "items": items });
    let holder = centered(sized(json!("100%"), json!("100%"), holder));
    let mut scene = Scene::settled(cx, in_rounder_box(holder));
    let panel = scene.at("panel").origin;
    let shown = [15.5, 18.].map(|at| scene.shows_picture_at(panel + point(px(at), px(at))));
    assert_eq!(shown, [false, true]);
}

/// The item is square and lies 14 points inside a corner whose arc passes 11.7 points from it. Its
/// shadow goes on for 10 points.
#[gpui::test]
fn a_shadow_is_cut_by_the_round_corners_around_it(cx: &mut TestAppContext) {
    let shadow = json!({ "selectors": [{ "shadow": { "box_shadow": {
        "color": hex("#00FF00"), "radius": 10, "blur_radius": 0, "offset_x": 0, "offset_y": 0,
    } } }] });
    let item = merged(empty(RED), json!({ "shadow": shadow }));
    let item = merged(
        centered(sized(json!("100%"), json!("100%"), item)),
        json!({ "margin": { "top": 14, "start": 14, "bottom": 14, "end": 14 } }),
    );
    let mut scene = Scene::settled(cx, in_rounder_box(item));
    let panel = scene.at("panel").origin;
    let shadows = [(8., 8.), (13., 13.), (8., 60.)]
        .map(|(x, y)| scene.shadows_at(panel + point(px(x), px(y))));
    assert_eq!(shadows, [0, 1, 1]);
}

/// The arc of these corners passes 17.6 points from each corner of the box.
fn very_round() -> Value {
    json!({ "border": { "radius": 60, "stroke_width": 10, "stroke_color": hex(BLUE) } })
}

/// `view` as large as a square panel, whose own arc passes 5.9 points from each corner.
fn in_square(view: Value) -> AirshipLayout {
    let placement = json!({
        "size": { "width": 200, "height": 200 }, "border": { "radius": 20 },
        "background_color": hex("#FFFFFF"),
    });
    let view = list("vertical", vec![sized(json!("100%"), json!("100%"), view)]);
    let form = json!({ "type": "form_controller", "identifier": "f", "submit": "submit_event" });
    layout(&modal(
        placement,
        json!({}),
        merged(form, json!({ "view": view })),
    ))
}

fn holding(content: Value) -> Value {
    json!({ "type": "button_layout", "identifier": "go", "view": content })
}

fn boxed(content: Value) -> Value {
    let item = centered(sized(json!("100%"), json!("100%"), content));
    json!({ "type": "container", "items": [item] })
}

fn red_check() -> Value {
    let red = json!({ "shapes": [
        { "type": "rectangle", "aspect_ratio": 1.0, "scale": 1.0, "color": hex(RED) },
    ] });
    json!({ "type": "checkbox", "bindings": { "selected": red, "unselected": red } })
}

fn red_stack(kind: &str) -> Value {
    let shape = json!({ "type": "rectangle", "color": hex(RED), "aspect_ratio": 1.0 });
    json!({ "type": kind, "identifier": "go", "items": [{ "type": "shape", "shape": shape }] })
}

/// Whether red shows `inset` points inside the top left corner of the panel.
fn is_red(scene: &mut Scene, inset: f32) -> bool {
    let at = scene.at("panel").origin + point(px(inset), px(inset));
    scene.colors_at(at).contains(&0xFF0000)
}

fn picture_button() -> Value {
    json!({ "type": "image_button", "identifier": "go", "image": {
        "type": "url", "url": "https://example.com/a.png", "media_fit": "center_crop",
    } })
}

#[gpui::test]
fn a_button_a_toggle_and_a_stack_leave_what_they_hold_square(cx: &mut TestAppContext) {
    let toggle = json!({ "type": "toggle", "identifier": "go", "style": red_check() });
    let check = |look: Value| {
        let input = json!({ "type": "checkbox", "reporting_value": "a", "style": red_check() });
        let view = merged(input, look);
        json!({ "type": "checkbox_controller", "identifier": "all", "view": view })
    };
    let straight = json!({ "border": { "stroke_width": 10, "stroke_color": hex(BLUE) } });
    let radio = merged(
        json!({ "type": "radio_input", "reporting_value": "a", "style": red_check() }),
        very_round(),
    );
    let radio = json!({ "type": "radio_input_controller", "identifier": "one", "view": radio });
    for (name, view, is_square) in [
        ("a layout", merged(holding(empty(RED)), very_round()), true),
        (
            "a stack",
            merged(red_stack("stack_image_view"), very_round()),
            true,
        ),
        ("a toggle", merged(toggle, very_round()), true),
        ("a check box", check(very_round()), false),
        ("a check box with a straight border", check(straight), true),
        ("a radio button", radio, false),
        (
            "a container",
            merged(boxed(empty(RED)), very_round()),
            false,
        ),
    ] {
        let mut scene = Scene::settled(cx, in_square(view));
        let shown = [3., 8., 12., 28.].map(|inset| is_red(&mut scene, inset));
        assert_eq!(shown, [false, false, is_square, true], "{name}");
    }
}

/// The Web SDK draws no border around them, so they fill the whole button.
#[gpui::test]
fn a_picture_and_a_stack_in_a_round_button_are_square(cx: &mut TestAppContext) {
    let insets = [3., 8.];
    let mut scene = Scene::settled(cx, in_square(merged(picture_button(), very_round())));
    let corner = scene.at("panel").origin;
    let shown = insets.map(|inset| scene.shows_picture_at(corner + point(px(inset), px(inset))));
    assert_eq!(shown, [false, true], "a picture");

    let stack = merged(red_stack("stack_image_button"), very_round());
    let mut scene = Scene::settled(cx, in_square(stack));
    let shown = insets.map(|inset| is_red(&mut scene, inset));
    assert_eq!(shown, [false, true], "a stack");
}

#[gpui::test]
fn a_press_counts_in_the_round_button_and_in_the_box_of_its_content(cx: &mut TestAppContext) {
    let round = merged(boxed(empty(RED)), json!({ "border": { "radius": 50 } }));
    let in_content = [false, false, true, true];
    let in_all = [false, true, true, true];
    let in_round = [false, false, false, true];
    for (name, view, expected) in [
        ("a layout", holding(empty(RED)), in_content),
        (
            "nothing to see",
            holding(json!({ "type": "empty_view" })),
            in_content,
        ),
        ("a round layout", holding(round), in_round),
        ("a picture", picture_button(), in_all),
        ("a stack", red_stack("stack_image_button"), in_all),
        ("words", button("go", json!({})), in_round),
    ] {
        let mut scene = Scene::settled(cx, in_square(merged(view, very_round())));
        let corner = scene.at("panel").origin;
        scene.reports();
        let taken = [3., 8., 12., 24.].map(|inset| {
            scene.wait(0.1);
            scene.click_at(corner + point(px(inset), px(inset)));
            taps(&mut scene) == 1
        });
        assert_eq!(taken, expected, "{name}");
    }
}

#[gpui::test]
fn a_press_on_a_check_box_or_radio_button_counts_in_its_round_shape(cx: &mut TestAppContext) {
    for kind in ["checkbox", "radio_input"] {
        let input = json!({
            "type": kind, "reporting_value": "a", "content_description": "own",
            "style": red_check(),
        });
        let view = merged(input, very_round());
        let controller = json!({
            "type": format!("{kind}_controller"), "identifier": "all", "view": view,
        });
        let mut scene = Scene::settled(cx, in_square(controller));
        let corner = scene.at("panel").origin;
        let is_on = [3., 8., 12., 24.].map(|inset| {
            scene.click_at(corner + point(px(inset), px(inset)));
            let toggled = scene.named("own")["toggled"].to_string();
            toggled.to_lowercase().contains("true")
        });
        assert_eq!(is_on, [false, false, false, true], "{kind}");
    }
}

/// Its box and what sticks out of its corners fade once, also where they meet.
#[gpui::test]
fn a_round_button_that_is_off_fades_as_one_picture(cx: &mut TestAppContext) {
    let off = json!({ "enabled": ["pager_next"] });
    let round = merged(boxed(empty(RED)), json!({ "border": { "radius": 50 } }));
    for (name, content) in [("square", empty(RED)), ("round", round)] {
        let view = merged(merged(holding(content), very_round()), off.clone());
        let mut scene = Scene::settled(cx, in_square(view));
        let corner = scene.at("panel").origin;
        let places = [(100., 5.), (30., 30.), (100., 100.), (100., 185.)];
        let shown = places.map(|(x, y)| scene.color_at(corner + point(px(x), px(y))));
        assert_eq!(shown, [0x9E9EFF, 0xFF9E9E, 0xFF9E9E, 0xFF9E9E], "{name}");
    }
}

/// They are infinite as one of GPUI's lengths.
#[gpui::test]
fn a_radius_and_a_border_without_measure_are_as_large_as_can_be(cx: &mut TestAppContext) {
    let view = |radius: f64, width: f64| {
        let border = json!({ "radius": radius, "stroke_width": width, "stroke_color": hex(BLUE) });
        let top = json!({ "horizontal": "start", "vertical": "top" });
        let half = sized(json!("100%"), json!("50%"), empty(RED));
        let half = merged(half, json!({ "position": top }));
        let half = json!({ "type": "container", "items": [half], "border": border });
        in_square(half)
    };
    for (radius, width) in [(100., 10.), (1e39, 10.), (1e308, 10.)] {
        let mut scene = Scene::settled(cx, view(radius, width));
        let shown = [12., 20., 28., 40.].map(|inset| is_red(&mut scene, inset));
        assert_eq!(shown, [false, false, false, true], "{radius}");
    }
    for width in [1e6, 1e39, 1e308] {
        let mut scene = Scene::settled(cx, view(0., width));
        let center = scene.at("panel").center();
        assert_eq!(scene.color_at(center), 0x0000FF, "{width}");
    }
}

#[gpui::test]
fn a_layout_can_be_tapped_on_its_border(cx: &mut TestAppContext) {
    let set = json!({ "type": "set", "key": "tapped", "value": true });
    let tap = json!({ "event_handlers": [{ "type": "tap", "state_actions": [set] }] });
    let read = visible_when(label("Read"), "tapped", json!(true));
    let straight = json!({ "border": { "stroke_width": 10, "stroke_color": hex(BLUE) } });
    let mut is_tapped = |kind: &str, border: &Value, x: f32, y: f32| {
        let look = merged(border.clone(), tap.clone());
        let view = match kind {
            "container" => json!({ "type": "container", "items": [] }),
            _ => list("vertical", vec![]),
        };
        let view = sized(json!(100), json!(100), merged(view, look));
        let items = vec![view, sized(json!(100), json!(40), read.clone())];
        let layout = in_square(with_state(list("vertical", items)));
        let mut scene = Scene::settled(cx, layout);
        // The list centres the box of 100 points in the panel of 200.
        let own = scene.at("panel").origin + point(px(50.), px(0.));
        scene.click_at(own + point(px(x), px(y)));
        scene.has("Read")
    };
    for kind in ["container", "list"] {
        for (border, x, y, is_hit) in [
            (&straight, 4., 50., true),
            (&straight, 50., 96., true),
            (&straight, 50., 50., true),
            (&straight, 50., 102., false),
            (&very_round(), 4., 50., true),
            (&very_round(), 18., 18., true),
            (&very_round(), 10., 10., false),
        ] {
            assert_eq!(is_tapped(kind, border, x, y), is_hit, "{kind} at {x}, {y}");
        }
    }
}

/// A press of a browser is as large as a pixel, which goes right and down from its place, and hits
/// what any part of it lies on.
#[gpui::test]
fn a_press_hits_an_arc_with_its_whole_pixel(cx: &mut TestAppContext) {
    // Where an arc of this radius passes the diagonal.
    for (radius, arc) in [(50, 14.64), (30, 8.79), (45, 13.18), (20, 5.86)] {
        let look = json!({ "border": { "radius": radius } });
        let button = sized(
            json!(100),
            json!(100),
            merged(button("go", json!({})), look),
        );
        let layout = in_square(list("vertical", vec![button]));
        let mut scene = Scene::settled(cx, layout);
        let pixel = 1. / scene.cx.update(|window, _| window.scale_factor());
        let own = scene.at("go");
        scene.reports();
        let mut hits = |inset: f32| {
            scene.wait(0.1);
            scene.click_at(own.origin + point(px(inset), px(inset)));
            taps(&mut scene) == 1
        };
        let around = [
            arc - pixel - 0.1,
            arc - pixel + 0.1,
            100. - arc - 0.1,
            100. - arc + 0.1,
        ];
        assert_eq!(
            around.map(&mut hits),
            [false, true, true, false],
            "{radius}"
        );
    }
}

/// The line of a shape is 10 points wide. An eighth of it stays free around the shape, and the
/// radius of 10 is the one of its middle, so that it is 15 points outside.
#[gpui::test]
fn the_line_of_a_shape_is_where_the_web_sdk_draws_it(cx: &mut TestAppContext) {
    let look = json!({ "shapes": [{
        "type": "rectangle", "color": hex(RED),
        "border": { "radius": 10, "stroke_width": 10, "stroke_color": hex(BLUE) },
    }] });
    let style = json!({ "type": "checkbox", "bindings": { "selected": look, "unselected": look } });
    let input = json!({ "type": "checkbox", "reporting_value": "a", "style": style });
    let view = json!({
        "type": "checkbox_controller", "identifier": "all",
        "view": list("vertical", vec![sized(json!(80), json!(80), input)]),
    });
    let mut scene = Scene::settled(cx, rounded(view));
    let area = scene.at("shape");
    let (line, fill) = (0x0000FF, 0xFF0000);

    let mut beside_the_top = |down: f32| {
        let at = point(area.center().x, area.top() + px(down));
        scene.paths_at(at)
    };
    assert_eq!(beside_the_top(1.), NONE);
    assert_eq!(beside_the_top(2.), [line]);
    assert_eq!(beside_the_top(10.5), [fill, line]);
    assert_eq!(beside_the_top(12.), [fill]);

    let mut in_the_corner = |inset: f32| scene.paths_at(area.origin + point(px(inset), px(inset)));
    assert_eq!(in_the_corner(5.), NONE);
    assert_eq!(in_the_corner(7.), [line]);
}
