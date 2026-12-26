//! Views in the top left corner of a box of 300 by 120 points. Where they are was measured in the
//! Web SDK, in Edge.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{TestAppContext, px};
use serde_json::{Value, json};

use crate::sample::*;
#[cfg(windows)]
use crate::selection::in_real_fonts;
use crate::support::{Scene, layout};

const RED: u32 = 0xFF0000;
const BLUE: u32 = 0x0000FF;

fn cell(width: Value, height: Value, view: Value) -> Value {
    let size = json!({ "width": 300, "height": 120 });
    modal(
        json!({ "size": size }),
        json!({}),
        stack(vec![at_start(sized(width, height, view))]),
    )
}

fn at_start(item: Value) -> Value {
    let start = json!({ "horizontal": "start", "vertical": "top" });
    merged(item, json!({ "position": start }))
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

fn colored(view: Value, color: &str) -> Value {
    merged(view, json!({ "background_color": hex(color) }))
}

fn auto(view: Value) -> Value {
    sized(json!("auto"), json!("auto"), view)
}

/// An image button without content.
fn shape_button() -> Value {
    json!({ "type": "stack_image_button", "identifier": "shape", "items": [
        { "type": "shape", "shape": { "type": "rectangle", "color": hex("#00FF00") } },
    ] })
}

/// What shows of the red and of the blue boxes.
fn seen(cx: &mut TestAppContext, scene: Value) -> [Vec<[f32; 4]>; 2] {
    let mut scene = Scene::settled(cx, layout(&scene));
    [RED, BLUE].map(|color| scene.boxes("panel", color))
}

#[gpui::test]
fn a_message_of_automatic_width_does_not_count_the_words_of_a_part(cx: &mut TestAppContext) {
    let words = sized(
        json!("50%"),
        json!("auto"),
        colored(label("One long word after another"), "#FF0000"),
    );
    let column = list("vertical", vec![words, blue(json!(56), json!(20))]);
    for kind in ["modal", "banner"] {
        for view in [column.clone(), stack(vec![centered(auto(column.clone()))])] {
            let size = json!({ "width": "auto", "height": "auto" });
            let place = json!({ "horizontal": "center", "vertical": "top" });
            let scene = json!({
                "version": 1,
                "presentation": {
                    "type": kind, "default_placement": { "size": size, "position": place },
                },
                "view": view,
            });
            let mut scene = Scene::settled(cx, layout(&scene));
            assert_eq!(scene.at("panel").size.width, px(56.), "{kind}");
            let [left, _, width, _] = scene.boxes("panel", RED)[0];
            assert_eq!([left, width], [14., 28.], "{kind}");
            assert_eq!(scene.boxes("panel", BLUE)[0][0], 0., "{kind}");
        }
    }
}

/// The button is as wide as its words, though it is half of a container that is no wider.
#[cfg(windows)]
#[test]
fn a_part_of_what_scrolls_sideways_keeps_its_words_in_one_row() {
    let go = merged(button("go", json!({})), json!({ "label": label("Ok") }));
    let half = sized(json!("50%"), json!("auto"), go.clone());
    let across = |view: Value| {
        let view = json!({ "type": "scroll_layout", "direction": "horizontal", "view": view });
        layout(&cell(json!(90), json!(60), view))
    };
    let mut alone = Default::default();
    in_real_fonts(across(stack(vec![centered(auto(go))])), |scene| {
        alone = scene.at("go").size;
    });
    in_real_fonts(across(stack(vec![centered(half)])), |scene| {
        assert_eq!(scene.at("go").size, alone);
    });
}

#[gpui::test]
fn a_pager_that_scrolls_sideways_is_as_wide_as_its_page(cx: &mut TestAppContext) {
    let page =
        json!({ "identifier": "one", "view": stack(vec![centered(red(json!(130), json!(20)))]) });
    let pager = json!({ "type": "pager", "items": [page] });
    for pager in [pager.clone(), with_state(pager)] {
        let across = json!({ "type": "scroll_layout", "direction": "horizontal", "view": pager });
        let tour = json!({ "type": "pager_controller", "identifier": "tour", "view": across });
        let [red, _] = seen(cx, cell(json!(150), json!("auto"), tour));
        assert_eq!(red, [[0., 0., 130., 20.]]);
    }
}

/// The row inside is 20 / (1 - 50%) wide, and the item of 100% gets what is left.
#[gpui::test]
fn a_row_with_a_part_in_it_leaves_room_for_an_item_of_the_whole_width(cx: &mut TestAppContext) {
    let words = sized(json!("50%"), json!("auto"), label("Some words"));
    let inner = auto(list(
        "horizontal",
        vec![words, sized(json!(20), json!(26), empty("#00FF00"))],
    ));
    let row = list(
        "horizontal",
        vec![
            red(json!("100%"), json!(20)),
            blue(json!(90), json!(28)),
            inner,
        ],
    );
    let [red, blue] = seen(cx, cell(json!("auto"), json!("auto"), row));
    let across = |boxes: Vec<[f32; 4]>| [boxes[0][0], boxes[0][2]];
    assert_eq!(across(red), [0., 170.]);
    assert_eq!(across(blue), [170., 90.]);
}

#[gpui::test]
fn a_button_keeps_its_height_when_the_part_beside_it_is_hidden(cx: &mut TestAppContext) {
    let hidden = visible_when(empty("#00FF00"), "is_open", json!(true));
    let items = vec![
        sized(json!("100%"), json!(18), hidden),
        sized(json!("auto"), json!(50), button("go", json!({}))),
    ];
    let row = list("horizontal", vec![auto(list("vertical", items))]);
    let scene = cell(json!("100%"), json!("auto"), with_state(row));
    let mut scene = Scene::settled(cx, layout(&scene));
    assert_eq!(scene.at("go").size.height, px(50.));
}

#[gpui::test]
fn a_grid_behind_a_controller_takes_the_whole_width(cx: &mut TestAppContext) {
    let grid = json!({
        "type": "grid_layout",
        "identifier": "grid",
        "config": { "columns": { "type": "fixed", "count": 2 } },
        "items": [red(json!(20), json!(10))],
        "background_color": hex("#0000FF"),
    });
    let grid = with_state(grid);
    for view in [grid.clone(), list("vertical", vec![auto(grid)])] {
        let [red, blue] = seen(cx, cell(json!("auto"), json!("auto"), view));
        assert_eq!(blue, [[0., 0., 300., 10.]]);
        assert_eq!(red, [[65., 0., 20., 10.]]);
    }
}

#[gpui::test]
fn a_grid_in_a_button_is_as_wide_as_the_column_whatever_the_margin(cx: &mut TestAppContext) {
    let grid = json!({
        "type": "grid_layout",
        "identifier": "grid",
        "config": { "columns": { "type": "fixed", "count": 2 } },
        "items": [red(json!(20), json!(10))],
        "background_color": hex("#0000FF"),
    });
    let button = json!({ "type": "button_layout", "identifier": "open", "view": grid });
    let mut item = auto(button);
    item["margin"] = json!({ "end": 4 });
    let [red, blue] = seen(
        cx,
        cell(json!("100%"), json!("auto"), list("vertical", vec![item])),
    );
    // Two of the 300 points lie to the left of the window.
    assert_eq!(blue, [[0., 0., 298., 10.]]);
    assert_eq!(red, [[63., 0., 20., 10.]]);
}

#[gpui::test]
fn a_grid_in_a_toggle_takes_the_whole_width(cx: &mut TestAppContext) {
    let toggle = json!({
        "type": "basic_toggle_layout",
        "identifier": "toggle",
        "on_toggle_on": {},
        "on_toggle_off": {},
        "view": {
            "type": "grid_layout",
            "identifier": "grid",
            "config": { "columns": { "type": "fixed", "count": 2 } },
            "items": [red(json!(20), json!(10))],
            "background_color": hex("#0000FF"),
        },
    });
    let row = list("horizontal", vec![auto(toggle)]);
    let [_, blue] = seen(cx, cell(json!("100%"), json!("auto"), row));
    assert_eq!(blue, [[0., 0., 300., 10.]]);
}

#[gpui::test]
fn a_part_beside_an_item_without_a_size_is_still_there(cx: &mut TestAppContext) {
    let gone = || auto(empty("#00FF00"));
    let row = list(
        "horizontal",
        vec![
            gone(),
            sized(
                json!("50%"),
                json!("auto"),
                stack(vec![centered(red(json!(40), json!(10)))]),
            ),
        ],
    );
    let row = list("horizontal", vec![auto(row), blue(json!(20), json!(17))]);
    let [red, blue] = seen(cx, cell(json!("100%"), json!("auto"), row));
    assert_eq!(
        (red, blue),
        (vec![[0., 3.5, 20., 10.]], vec![[40., 0., 20., 17.]])
    );
}

#[gpui::test]
fn a_row_in_a_whole_stack_makes_room_for_its_parts(cx: &mut TestAppContext) {
    let row = list(
        "horizontal",
        vec![blue(json!(40), json!(10)), red(json!("50%"), json!(10))],
    );
    let whole = stack(vec![centered(sized(json!("100%"), json!("auto"), row))]);
    let row = list(
        "horizontal",
        vec![
            sized(json!("100%"), json!("auto"), whole),
            sized(json!(100), json!(10), empty("#00FF00")),
        ],
    );
    let row = list("horizontal", vec![auto(row)]);
    let [red, blue] = seen(cx, cell(json!("100%"), json!("auto"), row));
    assert_eq!(blue, [[60., 0., 40., 10.]]);
    assert_eq!(red, [[100., 0., 40., 10.]]);
}

#[gpui::test]
fn a_pager_leaves_room_for_what_is_below_it(cx: &mut TestAppContext) {
    let page = json!({ "identifier": "one", "view": empty("#FF0000") });
    let pager = json!({ "type": "pager", "items": [page] });
    let tour = json!({ "type": "pager_controller", "identifier": "tour", "view": pager });
    let items = vec![
        sized(json!("100%"), json!("100%"), tour),
        blue(json!(20), json!(17)),
    ];
    let column = list("vertical", items);
    let [red, blue] = seen(cx, cell(json!("100%"), json!("auto"), column));
    assert_eq!(red, [[0., 0., 300., 103.]]);
    assert_eq!(blue, [[140., 103., 20., 17.]]);
}

#[gpui::test]
fn an_image_button_without_content_takes_no_room(cx: &mut TestAppContext) {
    let shape = |width: Value, height: i32| sized(width, json!(height), shape_button());
    let row = list(
        "horizontal",
        vec![shape(json!("auto"), 40), red(json!(17), json!(17))],
    );
    let [boxes, _] = seen(cx, cell(json!("100%"), json!("auto"), row));
    assert_eq!(boxes, [[0., 11.5, 17., 17.]]);

    let column = list(
        "vertical",
        vec![shape(json!("100%"), 20), red(json!(7), json!(17))],
    );
    let column = colored(column, "#0000FF");
    let [_, boxes] = seen(cx, cell(json!("auto"), json!("auto"), column));
    assert_eq!(boxes, [[0., 0., 7., 37.]]);
}

#[gpui::test]
fn the_margins_of_a_part_are_the_least_width_of_a_column(cx: &mut TestAppContext) {
    let margin = json!({ "margin": { "start": 7.75, "end": 7.75, "top": 0, "bottom": 0 } });
    let part = merged(sized(json!("33.3%"), json!("auto"), label("Words")), margin);
    let margin = json!({ "margin": { "start": 1.5, "end": 0.5, "top": 0, "bottom": 0 } });
    let rest = merged(sized(json!("auto"), json!(3), empty("#00FF00")), margin);
    let column = colored(list("vertical", vec![part, rest]), "#0000FF");
    let row = list("horizontal", vec![auto(column)]);
    let [_, blue] = seen(cx, cell(json!("100%"), json!("auto"), row));
    assert_eq!([blue[0][0], blue[0][2]], [0., 15.5]);
}

/// Each is so many times as large as the one around it that there is no number for it.
#[gpui::test]
fn boxes_without_end_come_to_an_end(cx: &mut TestAppContext) {
    let mut view = label("x");
    for _ in 0..14 {
        view = stack(vec![centered(sized(json!("1e39%"), json!("1e39%"), view))]);
    }
    let column = list("vertical", vec![auto(view), red(json!(20), json!(20))]);
    let [red, _] = seen(cx, cell(json!("100%"), json!("100%"), column));
    assert_eq!(red[0][2], 20.);
}

/// Where the first red box is in each frame until the scene in a window of this width stays as it is.
fn frames(scene: &mut Scene<'_>, width: f32) -> Vec<[f32; 4]> {
    let red = |window: &gpui::Window| {
        let scale = window.scale_factor();
        let mut quads = window.painted_quads().into_iter();
        let quad = quads.find(|quad| quad.background == gpui::rgb(RED).into())?;
        let shown = quad.bounds.intersect(&quad.content_mask.bounds);
        let (origin, size) = (shown.origin, shown.size);
        Some([origin.x, origin.y, size.width, size.height].map(|it| it.as_f32() / scale))
    };
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (log, view) = (seen.clone(), scene.view.clone());
    let watch = scene.page.update_in(scene.cx, |_, window, cx| {
        cx.observe_in(&view, window, move |_, _, window, _| {
            log.borrow_mut().extend(red(window))
        })
    });
    scene.resize_window(width, 640.);
    drop(watch);
    let last = scene.cx.update(|window, _| red(window)).expect("a red box");
    let mut frames = seen.take();
    // The view also tells of its changes while the last frame of the window before is there.
    frames.retain(|it| (it[2] - last[2]).abs() < 0.5);
    frames.push(last);
    frames
}

/// A height that follows from the width is right at once, not one frame later.
#[gpui::test]
fn words_have_room_in_the_first_frame_after_the_window_changes(cx: &mut TestAppContext) {
    const WORDS: &str = "Some words that go on for quite a while, so that they take more rows \
        when there is less room for them, and then some more words after that to be sure";
    let words = colored(label(WORDS), "#FF0000");
    let words = list("vertical", vec![sized(json!("100%"), json!("auto"), words)]);
    let pager = json!({ "type": "pager", "items": [
        { "identifier": "one", "view": words.clone() },
    ] });
    let place = |width: &str| {
        json!({
            "size": { "width": width, "height": "auto" },
            "position": { "horizontal": "center", "vertical": "top" },
        })
    };
    for view in [words, with_state(pager)] {
        for scene in [
            modal(place("80%"), json!({}), view.clone()),
            modal(place("100%"), json!({}), view.clone()),
            embedded(json!({ "width": "100%", "height": "auto" }), view.clone()),
        ] {
            let mut scene = Scene::settled(cx, layout(&scene));
            scene.page.update(scene.cx, |page, cx| {
                page.slot = gpui::size(gpui::relative(1.).into(), gpui::Length::Auto);
                cx.notify();
            });
            scene.cx.run_until_parked();
            for width in [480., 390., 900.] {
                let frames = frames(&mut scene, width);
                let last = frames[frames.len() - 1];
                assert!(
                    frames.iter().all(|it| *it == last),
                    "in {width}: {frames:?}"
                );
            }
        }
    }
}

/// A browser puts a button that is alone in a block in a line of text, with room for letters of
/// the page above and below it. Each has the height of the block, and top and height of what is in the button.
/// Measured with Edge, in Times New Roman.
#[cfg(windows)]
#[test]
fn a_button_alone_in_a_block_stands_in_a_line_of_text() {
    let words = |size: i32| {
        let look = json!({ "font_size": size, "color": hex("#000000") });
        colored(
            merged(label("Two"), json!({ "text_appearance": look })),
            "#0000FF",
        )
    };
    let kind = |kind: &str, view: Value| {
        json!({
            "type": kind, "identifier": kind, "reporting_value": "one",
            "on_toggle_on": {}, "on_toggle_off": {}, "view": view,
        })
    };
    let around = |kind: &str, view: Value| {
        let around = json!({ "type": kind, "identifier": "around", "submit": "submit_event" });
        colored(merged(around, json!({ "view": view })), "#FF0000")
    };
    let toggle = |view| kind("checkbox_toggle_layout", view);
    let checkbox = |view| around("checkbox_controller", view);
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical" });
    let scroll = |view| colored(merged(scroll.clone(), json!({ "view": view })), "#FF0000");
    let filled = |height: i32| {
        let item = sized(json!(50), json!(height), empty("#00FF00"));
        colored(stack(vec![centered(item)]), "#0000FF")
    };
    let first = sized(json!(30), json!(30), empty("#00FF00"));
    let row = list("horizontal", vec![first, auto(words(10))]);
    let row = colored(row, "#0000FF");
    let button = |view| kind("button_layout", view);
    let auto = json!("auto");
    for (what, height, view, expected) in [
        ("words", &auto, checkbox(toggle(words(10))), [18.4, 5., 12.]),
        (
            "large words",
            &auto,
            checkbox(toggle(words(24))),
            [28.8, 0., 28.8],
        ),
        (
            "a box",
            &auto,
            checkbox(toggle(filled(20))),
            [24.4, 0., 20.],
        ),
        ("a row", &auto, checkbox(toggle(row)), [34.4, 0., 30.]),
        (
            "a state",
            &auto,
            checkbox(with_state(toggle(words(10)))),
            [18.4, 5., 12.],
        ),
        (
            "a form",
            &auto,
            around("form_controller", button(words(10))),
            [18.4, 5., 12.],
        ),
        (
            "a scroll layout",
            &auto,
            scroll(button(words(10))),
            [18.4, 5., 12.],
        ),
        (
            "a height",
            &json!(15),
            checkbox(toggle(words(10))),
            [15., 3.5, 15.],
        ),
        (
            "a state alone",
            &auto,
            around("state_controller", button(words(10))),
            [12., 0., 12.],
        ),
    ] {
        in_real_fonts(layout(&cell(json!(140), height.clone(), view)), |scene| {
            scene.page.update(scene.cx, |page, cx| {
                page.font = Some("Times New Roman");
                cx.notify();
            });
            scene.cx.run_until_parked();
            let [red, blue] = [RED, BLUE].map(|color| scene.boxes("panel", color));
            assert!(
                !red.is_empty() && !blue.is_empty(),
                "{what}: {red:?} {blue:?}"
            );
            let found = [red[0][3], blue[0][1] - red[0][1], blue[0][3]];
            let is_near = found
                .iter()
                .zip(expected)
                .all(|(it, other)| (it - other).abs() < 0.51);
            assert!(is_near, "{what}: {found:?}, not {expected:?}");
        });
    }
}

#[gpui::test]
fn a_part_of_a_column_that_only_it_makes_wide_is_a_part_of_its_own_content(
    cx: &mut TestAppContext,
) {
    let part = colored(stack(vec![centered(blue(json!(90), json!(20)))]), "#FF0000");
    let part = sized(json!("50%"), json!("auto"), part);
    for (what, other, left, width) in [
        ("nothing", auto(empty("#00FF00")), 22.5, 45.),
        (
            "a box of a stated width",
            sized(json!(60), json!(10), empty("#00FF00")),
            15.,
            30.,
        ),
    ] {
        let column = list("vertical", vec![part.clone(), other]);
        let [red, _] = seen(cx, cell(json!("auto"), json!("auto"), column));
        assert_eq!(red, [[left, 0., width, 20.]], "beside {what}");
    }
}

#[gpui::test]
fn a_part_of_a_container_is_as_wide_as_its_content_beside_other_parts(cx: &mut TestAppContext) {
    let part = colored(stack(vec![centered(blue(json!(90), json!(20)))]), "#FF0000");
    let part = sized(json!("50%"), json!("auto"), part);
    let whole = sized(json!("100%"), json!(10), empty("#00FF00"));
    for (what, other, width) in [
        ("a column", list("vertical", vec![whole.clone()]), 90.),
        ("a container", stack(vec![centered(whole)]), 90.),
        ("nothing", empty("#00FF00"), 45.),
    ] {
        let view = stack(vec![centered(part.clone()), centered(auto(other))]);
        let [red, _] = seen(cx, cell(json!("auto"), json!("auto"), view));
        assert_eq!(red[0][2], width, "beside {what}");
    }
}

#[gpui::test]
fn a_grid_that_scrolls_sideways_has_columns_as_wide_as_their_content(cx: &mut TestAppContext) {
    let grid = json!({
        "type": "grid_layout",
        "identifier": "grid",
        "config": { "columns": { "type": "fixed", "count": 2 }, "column_spacing": { "type": "fixed", "space": 4 } },
        "items": [red(json!(90), json!(20)), blue(json!(30), json!(20))],
    });
    let wide = sized(json!(250), json!(10), empty("#00FF00"));
    let below = |size: &str| {
        let own = sized(json!(size), json!("auto"), grid.clone());
        list("vertical", vec![own, wide.clone()])
    };
    for (what, view, left) in [
        ("alone", grid.clone(), 0.),
        ("in a column", below("auto"), 63.),
        ("half of a column", below("50%"), 63.),
    ] {
        let view = json!({ "type": "scroll_layout", "direction": "horizontal", "view": view });
        let boxes = seen(cx, cell(json!("100%"), json!(60), view));
        let expected = [[left, 90.], [left + 94., 30.]];
        assert_eq!(boxes.map(|it| [it[0][0], it[0][2]]), expected, "{what}");
    }
}

#[gpui::test]
fn the_words_of_a_low_part_still_break_while_a_row_finds_its_width(cx: &mut TestAppContext) {
    let words = |color| colored(label("Some words that are longer than the room"), color);
    let part = sized(json!("25%"), json!(20), words("#FF0000"));
    let row = list("horizontal", vec![part, auto(words("#0000FF"))]);
    let around = stack(vec![centered(auto(row))]);
    // The row is 160 wide, so 20 of it are cut off on each side.
    let [red, blue] = seen(cx, cell(json!(120), json!("auto"), around));
    assert_eq!([red[0][0], red[0][2]], [0., 20.]);
    assert_eq!([blue[0][0], blue[0][2]], [20., 100.]);
}

/// GPUI puts edges on whole pixels, which makes the content here one pixel longer than the area.
#[gpui::test]
fn a_scroll_layout_as_long_as_its_content_has_no_bar(cx: &mut TestAppContext) {
    for (direction, width, height) in [("vertical", 40., 100.3), ("horizontal", 100.3, 40.)] {
        for at in [10.1, 10.2, 10.3, 10.4, 10.6, 10.8] {
            let view = red(json!(width), json!(height));
            let view = list("vertical", vec![view]);
            let view = json!({ "type": "scroll_layout", "direction": direction, "view": view });
            let margin = json!({ "margin": { "top": at, "start": at } });
            let view = stack(vec![at_start(merged(auto(view), margin))]);
            let scene = cell(json!("auto"), json!("auto"), view);
            let mut scene = Scene::settled(cx, layout(&scene));
            assert!(!scene.has("scrollbar"), "{direction} at {at}");
        }
    }
}

/// The screen of the test has two pixels for each of the layout.
#[gpui::test]
fn a_border_takes_whole_pixels_of_the_screen(cx: &mut TestAppContext) {
    for (stroke, width) in [(3., 3.), (1.4, 1.), (0.7, 0.5), (0.1, 0.5), (0., 0.)] {
        let border = json!({ "stroke_width": stroke, "stroke_color": hex("#00FF00") });
        let view = stack(vec![at_start(red(json!(40), json!(20)))]);
        let view = merged(view, json!({ "border": border }));
        let [red, _] = seen(cx, cell(json!("auto"), json!("auto"), view));
        assert_eq!(red, [[width, width, 40., 20.]], "a border of {stroke}");
    }
}

#[gpui::test]
fn a_part_of_the_height_of_its_own_content_is_as_high_as_that(cx: &mut TestAppContext) {
    let go = merged(
        button("go", json!({})),
        json!({ "label": label("Some words") }),
    );
    let mut high = |height: &str| {
        let part = sized(json!("30%"), json!(height), go.clone());
        let view = cell(json!(40), json!("auto"), stack(vec![centered(part)]));
        let button = Scene::settled(cx, layout(&view)).at("go");
        [button.top(), button.size.height]
    };
    assert_eq!(high("30%"), high("auto"));
}

#[gpui::test]
fn words_with_a_part_of_the_height_do_not_make_a_container_higher(cx: &mut TestAppContext) {
    let part = colored(label("Some words that need more than one line"), "#FF0000");
    let part = centered(sized(json!("50%"), json!("50%"), part));
    let other = at_start(sized(json!(100), json!(20), empty("#0000FF")));
    let view = stack(vec![other, part]);
    let [red, _] = seen(cx, cell(json!("auto"), json!("auto"), view));
    assert_eq!([red[0][1], red[0][3]], [5., 10.]);
}

#[gpui::test]
fn a_part_of_a_row_that_scrolls_sideways_makes_the_row_longer(cx: &mut TestAppContext) {
    let part = sized(json!("50%"), json!(20), colored(label("Ok"), "#0000FF"));
    let row = list("horizontal", vec![red(json!(90), json!(20)), part]);
    let view = json!({ "type": "scroll_layout", "direction": "horizontal", "view": row });
    let [red, blue] = seen(cx, cell(json!(290), json!(40), view));
    assert_eq!([red[0][0], red[0][2]], [0., 90.]);
    assert_eq!([blue[0][0], blue[0][2]], [90., 90.]);
}

#[gpui::test]
fn content_counts_in_whole_pixels_for_a_bar(cx: &mut TestAppContext) {
    for (high, content, has_bar) in [
        (40., 40.4, false),
        (40., 40.5, true),
        (40.3, 40.4, false),
        (40.3, 40.6, true),
    ] {
        for (direction, size) in [("vertical", [30., content]), ("horizontal", [content, 30.])] {
            let view = list("vertical", vec![red(json!(size[0]), json!(size[1]))]);
            let view = json!({ "type": "scroll_layout", "direction": direction, "view": view });
            let scene = cell(json!(high), json!(high), view);
            let mut scene = Scene::settled(cx, layout(&scene));
            assert_eq!(
                scene.has("scrollbar"),
                has_bar,
                "{direction} {content} in {high}"
            );
        }
    }
}

#[gpui::test]
fn a_part_of_a_squeezed_column_is_a_part_of_its_widest_item(cx: &mut TestAppContext) {
    let column = || {
        let words = colored(label("Ok"), "#FF0000");
        let items = vec![
            sized(json!("50%"), json!("auto"), words),
            blue(json!(90), json!(20)),
        ];
        list("vertical", items)
    };
    let row = list("horizontal", vec![auto(column())]);
    let [red, _] = seen(cx, cell(json!(50), json!("auto"), row));
    assert_eq!([red[0][0], red[0][2]], [2.5, 45.]);

    // The row tells this column how wide it is.
    let items = vec![
        sized(json!("50%"), json!("auto"), column()),
        sized(json!(20), json!(20), empty("#00FF00")),
    ];
    let row = list("horizontal", items);
    let [red, _] = seen(cx, cell(json!("auto"), json!("auto"), row));
    assert_eq!([red[0][0], red[0][2]], [5., 10.]);
}

#[gpui::test]
fn rows_without_room_still_make_a_label_wider(cx: &mut TestAppContext) {
    let [high, low] = [json!("auto"), json!(16)].map(|height| {
        let words = sized(json!("auto"), height, label("One\nTwo\nThree"));
        let row = list("horizontal", vec![words, red(json!(10), json!(10))]);
        seen(cx, cell(json!(300), json!("auto"), row))[0][0][0]
    });
    assert_eq!(high, low);
}

#[gpui::test]
fn a_least_height_in_whole_pixels_makes_no_column_higher(cx: &mut TestAppContext) {
    // Two rows are 33.6 high.
    let column = || {
        let words = sized(json!(90), json!("auto"), label("Some more words here"));
        list("vertical", vec![words, blue(json!(80), json!(18))])
    };
    let items = || vec![auto(column()), red(json!(90), json!(20))];
    for (height, top) in [(json!("auto"), 51.5), (json!(100), 51.5), (json!(60), 52.)] {
        let view = list("vertical", items());
        let [red, _] = seen(cx, cell(json!(300), height.clone(), view));
        assert_eq!(red[0][1], top, "{height}");
    }
}

#[gpui::test]
fn a_pager_is_exactly_as_wide_as_its_page(cx: &mut TestAppContext) {
    let page = || list("vertical", vec![blue(json!(10.3), json!(10))]);
    let pager = |id: &str| {
        json!({ "type": "pager_controller", "identifier": id, "view":
            { "type": "pager", "items": [{ "identifier": "one", "view": page() }] } })
    };
    let [plain, paged] = [
        vec![page(), page(), page()],
        ["a", "b", "c"].map(pager).to_vec(),
    ]
    .map(|views| {
        let mut items: Vec<_> = views.into_iter().map(auto).collect();
        items.push(red(json!(10), json!(10)));
        let row = list("horizontal", items);
        seen(cx, cell(json!(300), json!("auto"), row))[0][0][0]
    });
    assert_eq!(plain, paged);
}

#[gpui::test]
fn what_scrolls_is_rounded_where_it_lies(cx: &mut TestAppContext) {
    let blue = || list("vertical", vec![blue(json!(20), json!(10.4))]);
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical", "view": blue() });
    let [plain, moved] = [auto(blue()), sized(json!(100), json!(60), scroll)].map(|inner| {
        let column = list("vertical", vec![red(json!(20), json!(10.3)), inner]);
        let [_, blue] = seen(cx, cell(json!(300), json!(100), column));
        [blue[0][1], blue[0][3]]
    });
    assert_eq!(plain, moved);
}
