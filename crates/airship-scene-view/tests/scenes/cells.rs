//! Views in the top left corner of a box of 300 by 120 points. Where they are was measured in the
//! Web SDK, in Edge.

use gpui::{TestAppContext, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

const RED: u32 = 0xFF0000;
const BLUE: u32 = 0x0000FF;

fn stack(items: Vec<Value>) -> Value {
    json!({ "type": "container", "items": items })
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
