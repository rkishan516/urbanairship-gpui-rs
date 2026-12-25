//! How pictures fill their boxes.

use airship_layout::model::AirshipLayout;
use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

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

#[gpui::test]
fn a_centred_picture_is_as_large_as_its_box(cx: &mut TestAppContext) {
    let view = media(json!({ "media_fit": "center" }));
    let mut scene = Scene::settled(cx, alone(view));
    assert_eq!(scene.at("image"), scene.at("panel"));
}
