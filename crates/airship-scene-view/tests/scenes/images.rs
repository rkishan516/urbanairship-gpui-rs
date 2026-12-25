//! How pictures fill their boxes, and what is drawn around them.

use airship_layout::model::AirshipLayout;
use gpui::{TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

const GREEN: u32 = 0x00AA00;
const BLUE: u32 = 0x0000FF;
const WHITE: u32 = 0xFFFFFF;

fn media(extra: Value) -> Value {
    let picture = json!({
        "type": "media", "media_type": "image", "media_fit": "center_inside",
        "url": "https://example.com/a.png",
    });
    merged(picture, extra)
}

/// `view` as large as a modal of 100 by 40.
fn alone(view: Value) -> AirshipLayout {
    let size = json!({ "size": { "width": 100, "height": 40 } });
    layout(&modal(size, json!({}), view))
}

/// `view` with a green background and a blue line of four points around it.
fn framed(view: Value) -> AirshipLayout {
    let look = json!({
        "background_color": hex("#00AA00"),
        "border": { "stroke_width": 4, "stroke_color": hex("#0000FF") },
    });
    alone(merged(view, look))
}

/// The colour where the line of [`framed`] would be.
fn line(cx: &mut TestAppContext, view: Value) -> u32 {
    let mut scene = Scene::settled(cx, framed(view));
    let corner = scene.at("panel").origin;
    scene.color_at(corner + point(px(2.), px(2.)))
}

#[gpui::test]
fn a_centred_picture_is_as_large_as_its_box(cx: &mut TestAppContext) {
    let view = media(json!({ "media_fit": "center" }));
    let mut scene = Scene::settled(cx, alone(view));
    assert_eq!(scene.at("image"), scene.at("panel"));
}

#[gpui::test]
fn a_picture_takes_the_place_of_the_line_around_it(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, framed(media(json!({}))));
    assert_eq!(scene.at("image"), scene.at("panel"));
}

/// The Web SDK draws the line of a `border` around neither, and gives a stack in a
/// button no background.
#[gpui::test]
fn a_picture_has_no_line_around_it(cx: &mut TestAppContext) {
    let image = json!({ "type": "url", "url": "https://example.com/a.png" });
    let shape = json!({ "type": "rectangle", "aspect_ratio": 1, "color": hex("#000000") });
    let items = json!([{ "type": "shape", "shape": shape }]);
    let button = json!({ "type": "image_button", "identifier": "send", "image": image });
    let stack = json!({ "type": "stack_image_button", "identifier": "send", "items": items });
    assert_eq!(line(cx, media(json!({}))), GREEN);
    assert_eq!(line(cx, button), GREEN);
    assert_eq!(line(cx, stack), WHITE);
    assert_eq!(
        line(cx, json!({ "type": "stack_image_view", "items": items })),
        BLUE
    );
}
