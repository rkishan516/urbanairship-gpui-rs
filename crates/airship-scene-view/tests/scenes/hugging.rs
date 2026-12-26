//! Views of automatic size, which are as large as their content and no wider than the room they
//! have. The places were measured in the Web SDK, in a window of 480 by 640.

use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full};

const RED: u32 = 0xFF0000;
/// Two rows of words in 480 points, and one longer than that in a line.
const LONG: &str = "Many small words that go on until they no longer fit into one single row";

fn hugging(view: Value) -> Value {
    let place = json!({ "horizontal": "center", "vertical": "center" });
    merged(
        sized(json!("auto"), json!("auto"), view),
        json!({ "position": place }),
    )
}

fn stack(items: Vec<Value>) -> Value {
    let center = json!({ "position": { "horizontal": "center", "vertical": "center" } });
    let items = items.into_iter().map(|item| merged(center.clone(), item));
    json!({ "type": "container", "items": items.collect::<Vec<_>>() })
}

fn red(view: Value) -> Value {
    merged(view, json!({ "background_color": hex("#FF0000") }))
}

/// The left, the top, the width and the height of what shows of the one red box.
fn red_box(cx: &mut TestAppContext, view: Value) -> [f32; 4] {
    let mut scene = Scene::open(cx, full(view));
    scene.resize_window(480., 640.);
    scene.wait(0.5);
    let boxes = scene.boxes("panel", RED);
    let [only] = boxes[..] else {
        panic!("one red box, not {boxes:?}");
    };
    only
}

fn left_and_width(cx: &mut TestAppContext, view: Value) -> [f32; 2] {
    let [left, _, width, _] = red_box(cx, view);
    [left, width]
}

#[gpui::test]
fn a_text_in_a_column_goes_on_in_a_new_row(cx: &mut TestAppContext) {
    let column = list("vertical", vec![hugging(red(label(LONG)))]);
    let [left, top, width, height] = red_box(cx, column);
    assert_eq!([left, top, width], [0., 0., 480.]);
    assert!(
        (33.0..=34.).contains(&height),
        "two rows of 16.8, not {height}"
    );
}

#[gpui::test]
fn a_text_deep_in_boxes_of_automatic_width_is_no_wider_than_the_first(cx: &mut TestAppContext) {
    let column = |view| list("vertical", vec![hugging(view)]);
    let row = |view| list("horizontal", vec![hugging(view)]);
    let tap = |view| json!({ "type": "button_layout", "identifier": "tap", "view": view });
    let down = |view| json!({ "type": "scroll_layout", "direction": "vertical", "view": view });
    let words = || red(label(LONG));
    let long_button = merged(button("go", json!({})), json!({ "label": label(LONG) }));
    // The browser leaves room for a scroll bar of 15 beside a text that is wider than its room.
    let nested = [
        (column(column(column(words()))), 480., 33.6),
        (row(column(words())), 480., 33.6),
        (stack(vec![hugging(column(words()))]), 480., 33.6),
        (column(stack(vec![hugging(words())])), 480., 33.6),
        (column(tap(words())), 480., 33.6),
        (column(down(column(words()))), 465., 33.6),
        (column(red(long_button)), 480., 57.6),
    ];
    for (view, wide, high) in nested {
        let said = view.to_string();
        let [left, _, width, height] = red_box(cx, view);
        assert_eq!([left, width], [0., wide], "{said}");
        assert!((height - high).abs() < 1., "{height}, not {high}: {said}");
    }
}

/// The words of 71 letters are wider than the window, and all of them can be reached.
#[gpui::test]
fn a_text_that_scrolls_sideways_stays_in_one_row(cx: &mut TestAppContext) {
    let across = json!({
        "type": "scroll_layout", "direction": "horizontal", "view": red(label(LONG)),
    });
    let [_, _, width, height] = red_box(cx, list("vertical", vec![hugging(across)]));
    assert_eq!(width, 480.);
    assert!((height - 16.8).abs() < 1., "{height}");
}

#[gpui::test]
fn margins_and_borders_take_their_part_of_the_room(cx: &mut TestAppContext) {
    let margin = json!({ "margin": { "start": 20, "end": 10, "top": 3, "bottom": 5 } });
    let item = merged(hugging(red(label(LONG))), margin);
    let border = json!({ "border": { "stroke_width": 6, "stroke_color": hex("#000000") } });
    let column = list("vertical", vec![item]);
    assert_eq!(left_and_width(cx, column.clone()), [20., 450.]);
    let nested = list("vertical", vec![hugging(merged(column, border))]);
    assert_eq!(left_and_width(cx, nested), [26., 438.]);
}

fn points(width: f32, height: f32, view: Value) -> Value {
    sized(json!(width), json!(height), view)
}

/// Three boxes of 40 below each other, the first one red.
fn tower() -> Value {
    let colors = ["#FF0000", "#0000FF", "#00FF00"];
    let boxes = colors.map(|color| points(20., 40., empty(color)));
    list("vertical", boxes.into())
}

fn placed(vertical: &str, item: Value) -> Value {
    let place = json!({ "horizontal": "start", "vertical": vertical });
    merged(item, json!({ "position": place }))
}

#[gpui::test]
fn what_is_too_high_for_a_stack_goes_past_both_of_its_edges(cx: &mut TestAppContext) {
    for place in ["top", "center", "bottom"] {
        let low = stack(vec![placed(place, hugging(tower()))]);
        let low = stack(vec![placed("top", points(100., 100., low))]);
        assert_eq!(red_box(cx, low), [0., 0., 20., 30.], "{place}");
        let high = stack(vec![placed(place, hugging(tower()))]);
        let high = stack(vec![placed("top", points(100., 200., high))]);
        let top = red_box(cx, high)[1];
        let expected = [("top", 0.), ("center", 40.), ("bottom", 80.)];
        assert!(expected.contains(&(place, top)), "{place}: {top}");
    }
}

#[gpui::test]
fn what_is_too_high_for_a_row_shows_its_top(cx: &mut TestAppContext) {
    let beside = || points(10., 10., empty("#000000"));
    for items in [vec![hugging(tower())], vec![hugging(tower()), beside()]] {
        let count = items.len();
        let row = list("horizontal", items);
        let row = stack(vec![placed("top", points(100., 100., row))]);
        assert_eq!(red_box(cx, row)[3], 40., "{count} items");
    }
}

#[gpui::test]
fn a_row_higher_than_the_window_shows_its_top(cx: &mut TestAppContext) {
    let boxes = ["#FF0000", "#0000FF", "#00FF00"].map(|color| points(20., 300., empty(color)));
    let tall = || points(50., 900., list("vertical", boxes.to_vec()));
    for items in [
        vec![tall()],
        vec![tall(), points(10., 10., empty("#000000"))],
    ] {
        let count = items.len();
        let row = list("horizontal", items);
        let column = list("vertical", vec![sized(json!(260), json!("auto"), row)]);
        let [_, top, _, height] = red_box(cx, column);
        assert_eq!([top, height], [0., 300.], "{count} items");
    }
}

/// As wide as it has to be for the other items to fill the rest.
#[gpui::test]
fn a_part_of_a_row_of_automatic_width_is_a_part_of_what_it_needs(cx: &mut TestAppContext) {
    let part = |width: &str| sized(json!(width), json!(20), red(empty("#FF0000")));
    let row = |items| list("vertical", vec![hugging(list("horizontal", items))]);
    let fixed = || points(60., 20., empty("#0000FF"));
    let cases = [
        // 60 / (1 - 0.5) = 120
        (vec![fixed(), part("50%")], [240., 60.]),
        (vec![part("50%"), fixed()], [180., 60.]),
        (vec![fixed(), part("100%")], [60., 420.]),
    ];
    for (items, expected) in cases {
        let said = json!(items).to_string();
        assert_eq!(left_and_width(cx, row(items)), expected, "{said}");
    }
}

#[gpui::test]
fn a_grid_in_a_row_takes_the_room_that_the_others_leave(cx: &mut TestAppContext) {
    let grid = json!({
        "type": "grid_layout",
        "identifier": "grid",
        "config": { "columns": { "type": "fixed", "count": 2 } },
        "items": [merged(points(20., 20., empty("#00FF00")), json!({ "identifier": "one" }))],
    });
    let row = |items| column(vec![list("horizontal", items)]);
    let beside = |view| row(vec![hugging(red(grid.clone())), view]);
    let fixed = beside(points(40., 20., empty("#0000FF")));
    assert_eq!(red_box(cx, fixed), [0., 0., 440., 20.]);
    // Ten letters of 8.4.
    let words = beside(hugging(label("Some words")));
    assert_eq!(red_box(cx, words), [0., 0., 396., 20.]);
}

/// The words are 84 wide, the longer ones 168.
#[gpui::test]
fn a_part_of_a_box_of_automatic_width_adds_nothing_to_that_width(cx: &mut TestAppContext) {
    let words = |width: &str| sized(json!(width), json!("auto"), label("Some words"));
    let part = |width: &str| red_words(json!(width), "Some words");
    let long = || red_words(json!("50%"), "Some words Some word");
    let mut width_in = |direction: &str, items: Vec<Value>| {
        let inner = match direction {
            "over" => stack(items),
            direction => list(direction, items),
        };
        red_box(cx, list("vertical", vec![hugging(inner)]))[2].round()
    };
    let space = || points(90., 10., empty("#000000"));
    assert_eq!(width_in("vertical", vec![part("50%"), space()]), 45.);
    let shorter = vec![long(), words("auto")];
    assert_eq!(width_in("vertical", shorter), 42.);

    for direction in ["vertical", "over"] {
        let alone = vec![part("50%")];
        assert_eq!(width_in(direction, alone), 84., "{direction}");
        let with_part = vec![long(), words("70%")];
        assert_eq!(width_in(direction, with_part), 168., "{direction}");
    }
    let alone = vec![part("50%")];
    assert_eq!(width_in("horizontal", alone), 42.);
}

fn red_words(width: Value, text: &str) -> Value {
    sized(width, json!("auto"), red(label(text)))
}

/// The left and the width of the view that `selector` finds in a stack that is 60 wide, also of
/// what the stack cuts. In whole points.
fn in_a_stack(
    cx: &mut TestAppContext,
    horizontal: &str,
    item: Value,
    selector: &'static str,
) -> [f32; 2] {
    let place = json!({ "horizontal": horizontal, "vertical": "center" });
    let stack = points(
        60.,
        100.,
        stack(vec![merged(item, json!({ "position": place }))]),
    );
    let row = merged(
        list("vertical", vec![stack]),
        json!({ "identifier": "all" }),
    );
    let mut scene = Scene::open(cx, full(row));
    scene.resize_window(480., 640.);
    scene.wait(0.5);
    let left = f32::from(scene.at("all").center().x) - 30.;
    let bounds = scene.at(selector);
    let [x, width] = [bounds.origin.x, bounds.size.width].map(f32::from);
    [(x - left).trunc(), width.trunc()]
}

/// The word is 92.4 wide, the row of words 84. The Web SDK keeps the words in one row where the
/// height in points has no room for two.
#[gpui::test]
fn what_is_too_wide_for_a_stack_goes_past_the_edges_that_its_place_leaves(cx: &mut TestAppContext) {
    let word = || sized(json!("auto"), json!("auto"), label("Unbreakable"));
    let words = |height| sized(json!("auto"), height, label("Some words"));
    for (place, word_left, words_left) in [
        ("start", 0., 0.),
        ("center", -16., -12.),
        ("end", -32., -24.),
    ] {
        assert_eq!(
            in_a_stack(cx, place, word(), "Unbreakable"),
            [word_left, 92.],
            "{place}"
        );
        for height in [json!(20), json!("33%")] {
            assert_eq!(
                in_a_stack(cx, place, words(height), "Some words"),
                [words_left, 84.],
                "{place}"
            );
        }
    }
    for height in ["auto", "50%", "100%"] {
        let [_, width] = in_a_stack(cx, "center", words(json!(height)), "Some words");
        assert!(width <= 60., "in two rows, not {width} wide");
    }
    let wide = || points(90., 10., empty("#FF0000"));
    let column = merged(
        list("vertical", vec![wide()]),
        json!({ "identifier": "column" }),
    );
    let column = sized(json!("auto"), json!("auto"), column);
    assert_eq!(in_a_stack(cx, "center", column, "column"), [-15., 90.]);
}

fn icon(scale: f64) -> Value {
    let icon = json!({ "type": "icon", "icon": "close", "color": hex("#000000"), "scale": scale });
    json!({ "type": "icon_view", "icon": icon })
}

/// A browser makes a drawing without a size 300 wide, and no wider than its room. In a room 150
/// wide it is 75 high at half the scale, and half as wide as that.
#[gpui::test]
fn an_icon_of_automatic_size_fills_its_room(cx: &mut TestAppContext) {
    let expected = [
        (480, 1., [300., 300.]),
        (150, 1., [150., 150.]),
        (150, 0.5, [37.5, 75.]),
        (150, 2., [150., 150.]),
    ];
    for (room, scale, size) in expected {
        let column = list("vertical", vec![hugging(red(icon(scale)))]);
        let column = sized(json!(room), json!("100%"), column);
        let [.., width, height] = red_box(cx, list("vertical", vec![column]));
        assert_eq!([width, height], size, "{room} wide, scale {scale}");
    }
}

#[gpui::test]
fn an_icon_with_one_side_is_as_large_as_its_scale_says(cx: &mut TestAppContext) {
    let auto = || json!("auto");
    let expected = [
        ([json!(40), auto()], 1., [40., 40.]),
        ([json!(40), auto()], 0.5, [40., 20.]),
        ([json!(40), auto()], 2., [40., 40.]),
        ([auto(), json!(40)], 1., [40., 40.]),
        ([auto(), json!(40)], 0.5, [20., 40.]),
        ([auto(), json!(40)], 2., [80., 40.]),
    ];
    for ([width, height], scale, size) in expected {
        let name = format!("{width} by {height}, scale {scale}");
        let item = sized(width, height, red(icon(scale)));
        let [.., width, height] = red_box(cx, list("vertical", vec![item]));
        assert_eq!([width, height], size, "{name}");
    }
}

/// The words are 84 wide.
#[gpui::test]
fn an_icon_in_a_row_takes_what_the_words_leave(cx: &mut TestAppContext) {
    let row = vec![hugging(red(icon(1.))), hugging(label("Some words"))];
    let row = sized(json!(300), json!("auto"), list("horizontal", row));
    let [left, _, width, height] = red_box(cx, list("vertical", vec![row]));
    assert_eq!([left, width, height], [90., 216., 216.]);
}
