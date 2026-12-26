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
    json!({ "type": "container", "items": items })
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
    let nested = [
        (column(column(column(words()))), 33.6),
        (row(column(words())), 33.6),
        (stack(vec![hugging(column(words()))]), 33.6),
        (column(stack(vec![hugging(words())])), 33.6),
        (column(tap(words())), 33.6),
        (column(down(column(words()))), 33.6),
        (column(red(long_button)), 57.6),
    ];
    for (view, high) in nested {
        let said = view.to_string();
        let [left, _, width, height] = red_box(cx, view);
        assert_eq!([left, width], [0., 480.], "{said}");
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
