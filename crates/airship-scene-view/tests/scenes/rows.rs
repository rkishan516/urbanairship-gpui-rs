//! How high texts are. The Web SDK stacks rows of 1.2 times the font size with their fractions
//! of a pixel. The window of the tests has two device pixels in each pixel, so an edge lies on a
//! half pixel at best.

use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

const RED: u32 = 0xFF0000;

/// The top and the bottom of each red box in a modal of 300 by 200, with the items in a column
/// at its `vertical` end.
fn red_boxes(cx: &mut TestAppContext, vertical: &str, items: Vec<Value>) -> Vec<[f32; 2]> {
    let column = sized(json!("100%"), json!("auto"), list("vertical", items));
    let place = json!({ "horizontal": "center", "vertical": vertical });
    let item = merged(column, json!({ "position": place }));
    let stack = json!({ "type": "container", "items": [item] });
    let size = json!({ "width": 300, "height": 200 });
    let scene = modal(json!({ "size": size }), json!({}), stack);
    let mut scene = Scene::settled(cx, layout(&scene));
    let boxes = scene.boxes("panel", RED);
    boxes.iter().map(|it| [it[1], it[1] + it[3]]).collect()
}

fn text(words: &str) -> Value {
    sized(json!("100%"), json!("auto"), label(words))
}

fn line() -> Value {
    sized(json!("100%"), json!(1), empty("#FF0000"))
}

/// Each is 43.2 high. The web draws the edges at the nearest pixel, too.
#[gpui::test]
fn buttons_above_the_bottom_edge_keep_the_fractions_of_their_heights(cx: &mut TestAppContext) {
    let go = || {
        let words = label("Go");
        let looks = merged(words["text_appearance"].clone(), json!({ "font_size": 16 }));
        let words = merged(words, json!({ "text_appearance": looks }));
        let looks = json!({ "label": words, "background_color": hex("#FF0000") });
        sized(json!(200), json!("auto"), button("go", looks))
    };
    let found = red_boxes(cx, "bottom", vec![go(), go(), go()]);
    assert_eq!(found, [[70.5, 113.5], [113.5, 157.], [157., 200.]]);
}

/// A row is 16.8 high.
#[gpui::test]
fn what_is_below_texts_is_where_the_sum_of_their_rows_ends(cx: &mut TestAppContext) {
    let ten = || (0..10).map(|_| text("One row")).collect::<Vec<_>>();
    let two_rows = "Words that need more than a single row in this narrow box";
    for (name, texts, wanted) in [
        ("ten texts", ten(), 168.),
        ("a hard break", vec![text("One\nTwo")], 33.5),
        ("a wrapped text", vec![text(two_rows)], 33.5),
    ] {
        let below = texts.into_iter().chain([line()]).collect();
        assert_eq!(
            red_boxes(cx, "top", below),
            [[wanted, wanted + 1.]],
            "{name}"
        );
    }
}
