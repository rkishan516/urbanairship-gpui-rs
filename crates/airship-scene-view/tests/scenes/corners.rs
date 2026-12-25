//! Round corners cut what is inside them, also while it moves.

use airship_layout::model::AirshipLayout;
use gpui::{Background, TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

const RED: &str = "#FF0000";
const BLUE: &str = "#0000FF";

/// A white modal of 300 by 200 points with corners of 20 points.
fn rounded(view: Value) -> AirshipLayout {
    let placement = json!({
        "size": { "width": 300, "height": 200 }, "border": { "radius": 20 },
        "background_color": hex("#FFFFFF"),
    });
    layout(&modal(placement, json!({}), view))
}

/// The colour that shows `x` and `y` points from the top left of the panel.
fn seen(scene: &mut Scene, x: f32, y: f32) -> &'static str {
    let at = scene.at("panel").origin + point(px(x), px(y));
    let fill = scene.fill_at(at);
    if fill == Some(Background::from(gpui::rgb(0xFF0000))) {
        "red"
    } else if fill == Some(Background::from(gpui::rgb(0x0000FF))) {
        "blue"
    } else {
        "other"
    }
}

/// The colour `inset` points inside each corner of the panel, clockwise from
/// the top left. The arc of a corner passes 5.9 points from it.
fn in_corners(scene: &mut Scene, inset: f32) -> [&'static str; 4] {
    let far = (300. - inset, 200. - inset);
    [(inset, inset), (far.0, inset), far, (inset, far.1)].map(|(x, y)| seen(scene, x, y))
}

#[gpui::test]
fn what_scrolls_is_cut_by_round_corners(cx: &mut TestAppContext) {
    let tall = list(
        "vertical",
        vec![sized(json!("100%"), json!(600), empty(RED))],
    );
    let view = json!({ "type": "scroll_layout", "direction": "vertical", "view": tall });
    let mut scene = Scene::open(cx, rounded(view));
    scene.wait(0.5);
    // The scroll bar lies in the corners on the right.
    let beside_the_bar = ["red", "other", "other", "red"];
    assert_eq!(in_corners(&mut scene, 10.), beside_the_bar);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "at rest");
    let middle = scene.at("panel").center();
    scene.wheel(middle, point(px(0.), px(-50.)));
    assert_eq!(in_corners(&mut scene, 10.), beside_the_bar);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "on its way");
}

/// The bar is narrower than two corners. The arc passes 5.9 points from a corner.
#[gpui::test]
fn a_scroll_bar_is_cut_by_round_corners(cx: &mut TestAppContext) {
    let tall = list(
        "vertical",
        vec![sized(json!("100%"), json!(600), empty(RED))],
    );
    let view = json!({ "type": "scroll_layout", "direction": "vertical", "view": tall });
    let mut scene = Scene::settled(cx, rounded(view));
    let corner = scene.at("scrollbar").top_right();
    let track = Some(Background::from(gpui::rgb(0xFCFCFC)));
    let mut is_track = |inset: f32| scene.fill_at(corner + point(px(-inset), px(inset))) == track;
    assert_eq!([4., 7.].map(&mut is_track), [false, true]);
}

#[gpui::test]
fn pages_that_slide_are_cut_by_round_corners(cx: &mut TestAppContext) {
    let page = |name: &str, color: &str| json!({ "identifier": name, "view": empty(color) });
    let pages = vec![page("one", RED), page("two", BLUE)];
    let mut scene = Scene::open(cx, rounded(tour(json!({}), pages, vec![])));
    scene.wait(0.5);
    assert_eq!(in_corners(&mut scene, 10.), ["red"; 4]);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "at rest");

    let middle = scene.at("panel").center();
    scene.start_drag(middle, point(px(-100.), px(0.)));
    assert_eq!(in_corners(&mut scene, 10.), ["red", "blue", "blue", "red"]);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "on their way");
    let beside = [(199., 1.), (201., 1.), (199., 199.), (201., 199.)];
    assert_eq!(
        beside.map(|(x, y)| seen(&mut scene, x, y)),
        ["red", "blue", "red", "blue"],
        "the pages meet with square corners"
    );

    scene.release(middle + point(px(-100.), px(0.)));
    scene.wait(0.1);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "while it slides");
    scene.wait(0.5);
    assert_eq!(in_corners(&mut scene, 10.), ["blue"; 4]);
    assert_eq!(in_corners(&mut scene, 2.), ["other"; 4], "at rest again");
}

#[gpui::test]
fn a_button_that_is_off_is_cut_by_round_corners(cx: &mut TestAppContext) {
    let go = button("go", json!({ "enabled": ["pager_next"] }));
    let items = vec![
        sized(json!("100%"), json!(60), go),
        sized(json!("100%"), json!(600), empty(BLUE)),
    ];
    let view = json!({
        "type": "scroll_layout", "direction": "vertical", "background_color": hex("#FFFF00"),
        "view": list("vertical", items),
    });
    let pages = vec![page("last", json!({ "view": view }))];
    let mut scene = Scene::settled(cx, rounded(tour(json!({}), pages, vec![])));
    let panel = scene.at("panel");
    scene.wheel(panel.center(), point(px(0.), px(-30.)));
    let mut color = |inset: f32| scene.color_at(panel.origin + point(px(inset), px(inset)));
    assert_eq!(color(10.), 0xFFFF61, "the pale button");
    assert_eq!(color(2.), 0xFFFFFF, "the window");
}
