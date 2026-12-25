//! How large text fields and dropdowns are, and where they draw their text.

use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full};

/// What a field without a width takes in the font of the tests at 16 px: 19 letters of 9.6 px,
/// the 24 px of the widest one and 5 px of padding on each side.
const OWN_WIDTH: f32 = 217.;

fn auto(view: Value) -> Value {
    sized(json!("auto"), json!("auto"), view)
}

fn width(scene: &mut Scene<'_>, field: &'static str) -> f32 {
    scene.at(field).size.width.as_f32()
}

/// Measured with the Web SDK, whose fields have the size of an `<input size="20">`.
#[gpui::test]
fn a_field_without_a_width_has_room_for_twenty_letters(cx: &mut TestAppContext) {
    let long = json!({ "place_holder": "Longer than the whole field, which does not matter" });
    let border = json!({ "border": { "stroke_color": hex("#ff0000"), "stroke_width": 3 } });
    let row = list(
        "horizontal",
        vec![
            auto(text_input("beside", "text", json!({}))),
            auto(label("a")),
        ],
    );
    let views = vec![
        auto(text_input("name", "text", json!({}))),
        auto(text_input("age", "number", json!({}))),
        auto(text_input("email", "email", long)),
        auto(text_input("framed", "text", border)),
        auto(row),
        sized(
            json!("auto"),
            json!(40),
            text_input("high", "text", json!({})),
        ),
    ];
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
    for field in ["name", "age", "email", "beside", "high"] {
        assert_eq!(width(&mut scene, field), OWN_WIDTH, "{field}");
    }
    assert_eq!(width(&mut scene, "framed"), OWN_WIDTH + 6.);
    scene.fill("name", "Longer than the whole field, which does not matter");
    assert_eq!(width(&mut scene, "name"), OWN_WIDTH);
}

#[gpui::test]
fn a_field_without_a_width_shrinks_to_its_container(cx: &mut TestAppContext) {
    let position = json!({ "horizontal": "center", "vertical": "center" });
    let item = merged(
        auto(text_input("name", "text", json!({}))),
        json!({ "position": position }),
    );
    let narrow = json!({ "type": "container", "items": [item] });
    let views = vec![sized(json!(150), json!(60), narrow)];
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
    assert_eq!(width(&mut scene, "name"), 150.);
}

#[gpui::test]
fn a_field_with_a_width_keeps_it(cx: &mut TestAppContext) {
    let name = text_input("name", "text", json!({}));
    let views = vec![sized(json!(300), json!("auto"), name)];
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
    assert_eq!(width(&mut scene, "name"), 300.);
}
