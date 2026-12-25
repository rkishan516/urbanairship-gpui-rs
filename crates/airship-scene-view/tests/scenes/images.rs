//! How pictures fill their boxes, and what is drawn around them.

use airship_layout::model::AirshipLayout;
use gpui::{Pixels, Size, TestAppContext, point, px, size};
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

fn size_of(width: f32, height: f32) -> Size<Pixels> {
    size(px(width), px(height))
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

#[gpui::test]
fn a_picture_with_only_a_height_is_as_wide_as_its_proportions_say(cx: &mut TestAppContext) {
    for parent in ["row", "column", "container"] {
        let size = json!({ "width": "auto", "height": 30 });
        let item = json!({ "view": media(json!({})), "size": size });
        let view = match parent {
            "row" => json!({ "type": "linear_layout", "direction": "horizontal", "items": [item] }),
            "column" => {
                json!({ "type": "linear_layout", "direction": "vertical", "items": [item] })
            }
            _ => json!({ "type": "container", "items": [merged(item, json!({
                "position": { "horizontal": "start", "vertical": "top" }
            }))] }),
        };
        let mut scene = Scene::settled(cx, alone(view));
        assert_eq!(scene.at("image").size, size_of(30., 30.), "{parent}");
    }
}

/// The Web SDK gives such a picture the whole height of the container, without
/// taking its margins off, and shows it in the middle of that.
#[gpui::test]
fn a_picture_of_free_height_is_in_the_middle_of_its_container(cx: &mut TestAppContext) {
    let top_of = |cx: &mut TestAppContext, vertical: &str, height: Value| {
        let picture = json!({ "type": "container", "items": [{
            "view": media(json!({})),
            "size": { "width": 60, "height": "auto" },
            "position": { "horizontal": "start", "vertical": vertical },
            "margin": { "top": 20, "bottom": 10, "start": 0, "end": 0 },
        }] });
        let box_of = json!({ "size": { "width": 200, "height": height } });
        let mut scene = Scene::settled(cx, layout(&modal(box_of, json!({}), picture)));
        let (image, panel) = (scene.at("image"), scene.at("panel"));
        assert_eq!(image.size, size_of(60., 60.));
        f32::from(image.top() - panel.top())
    };
    assert_eq!(top_of(cx, "top", json!(100)), 40.);
    assert_eq!(top_of(cx, "center", json!(100)), 25.);
    assert_eq!(top_of(cx, "bottom", json!(100)), 10.);
    for vertical in ["top", "center", "bottom"] {
        assert_eq!(top_of(cx, vertical, json!("auto")), 20., "{vertical}");
    }
}

/// The Web SDK shrinks only the height of a picture in a stack, and never one in a button.
#[gpui::test]
fn a_scaled_picture_keeps_its_width(cx: &mut TestAppContext) {
    let mut size = |view: Value| Scene::settled(cx, alone(view)).at("image").size;
    let mut stacked = |scale: f64| {
        size(json!({ "type": "stack_image_view", "items": [{
            "type": "image_url", "url": "https://example.com/a.png",
            "media_fit": "center_inside", "scale": scale,
        }] }))
    };
    assert_eq!(stacked(0.5), size_of(100., 20.));
    assert_eq!(stacked(2.), size_of(100., 40.));
    let button = json!({ "type": "image_button", "identifier": "send", "image": {
        "type": "url", "url": "https://example.com/a.png",
        "media_fit": "center_inside", "scale": 0.5,
    } });
    assert_eq!(size(button), size_of(100., 40.));
}

#[gpui::test]
fn a_cropped_picture_shows_the_part_that_the_layout_names(cx: &mut TestAppContext) {
    // The picture is a square as wide or as high as the longer side of the box.
    for (horizontal, vertical, [width, height], middle) in [
        ("start", "top", [100, 40], [50., 50.]),
        ("start", "center", [100, 40], [50., 20.]),
        ("start", "bottom", [100, 40], [50., -10.]),
        ("start", "bottom", [40, 100], [50., 50.]),
        ("center", "bottom", [40, 100], [20., 50.]),
        ("end", "bottom", [40, 100], [-10., 50.]),
    ] {
        let position = json!({ "horizontal": horizontal, "vertical": vertical });
        let view = media(json!({ "media_fit": "fit_crop", "position": position }));
        let size = json!({ "size": { "width": width, "height": height } });
        let mut scene = Scene::settled(cx, layout(&modal(size, json!({}), view)));
        let middle = point(px(middle[0]), px(middle[1]));
        assert_eq!(
            scene.picture_middles("panel"),
            [middle],
            "{position} {width}"
        );
    }
}
