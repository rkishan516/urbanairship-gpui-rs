//! What a view that lacks a part looks like. The places are those at which the Web SDK 2.25.2
//! shows the same layouts, except where a test says otherwise.

use gpui::{TestAppContext, px};
use serde_json::{Value, json};

use crate::sample::{label, list, sized};
use crate::support::{Scene, full};

/// The view between two labels, 100 high if `height` is.
fn between(view: Value, height: Value) -> Value {
    let rows = [
        sized(json!("100%"), json!(20), label("Before")),
        sized(json!("auto"), height, view),
        sized(json!("100%"), json!(20), label("After")),
    ];
    list("vertical", rows.to_vec())
}

fn gap(scene: &mut Scene) -> gpui::Pixels {
    scene.at("After").top() - scene.at("Before").bottom()
}

#[gpui::test]
fn an_icon_that_is_not_there_takes_no_room(cx: &mut TestAppContext) {
    let black = json!({ "default": { "hex": "#000000" } });
    for icon in [
        json!(null),
        json!({ "type": "icon", "color": black }),
        json!({ "type": "icon", "icon": "hologram", "color": black }),
    ] {
        let view = json!({ "type": "icon_view", "icon": icon });
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, full(between(view, json!("auto"))));
        assert_eq!(gap(&mut scene), px(0.), "{icon}");
    }
}

#[gpui::test]
fn a_page_or_a_video_without_an_address_leaves_its_place_empty(cx: &mut TestAppContext) {
    for view in [
        json!({ "type": "web_view" }),
        json!({ "type": "web_view", "url": null }),
        json!({ "type": "media", "media_type": "video" }),
        json!({ "type": "media", "media_type": "video", "url": null }),
    ] {
        let mut cx = cx.clone();
        let layout = full(between(view.clone(), json!(100)));
        let mut scene = Scene::settled(&mut cx, layout);
        assert_eq!(gap(&mut scene), px(100.), "{view}");
        assert!(!scene.has("way_out"), "{view}");
    }
}

/// The Web SDK puts these cells on top of each other in one row, where nobody can read them.
#[gpui::test]
fn cells_of_a_grid_without_columns_come_below_each_other(cx: &mut TestAppContext) {
    let cell = |name: &str| sized(json!("100%"), json!(30), label(name));
    for columns in [
        json!({ "count": 2 }),
        json!({ "type": "fixed" }),
        json!({ "type": "odd", "count": 2 }),
    ] {
        let view = json!({
            "type": "grid_layout", "config": { "columns": columns },
            "items": [cell("one"), cell("two")],
        });
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, full(view));
        let (one, two) = (scene.at("one"), scene.at("two"));
        assert_eq!(two.origin.x, one.origin.x, "{columns}");
        assert_eq!(two.top() - one.top(), px(30.), "{columns}");
    }
}
