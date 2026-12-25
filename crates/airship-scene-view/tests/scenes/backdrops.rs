//! The layers behind the content of a view: how they move with it and how
//! they mix.

use airship_layout::environment::LayoutDirection;
use airship_layout::model::AirshipLayout;
use gpui::{Background, TestAppContext, linear_color_stop, linear_gradient, point, px, rgb};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, Scene, layout};

const RED: &str = "#FF0000";
const BLUE: &str = "#0000FF";

/// From red to blue, with what else the layer says.
fn gradient(angle: f32, extra: Value) -> Value {
    let stop = |color: &str, at: f64| json!({ "color": hex(color), "position": at });
    let gradient = json!({ "angle": angle, "stops": [stop(RED, 0.), stop(BLUE, 1.)] });
    merged(json!({ "type": "gradient", "gradient": gradient }), extra)
}

fn moving(factor: f64) -> Value {
    json!({ "parallax": { "factor": factor } })
}

fn color(value: &str, extra: Value) -> Value {
    merged(json!({ "type": "color", "color": hex(value) }), extra)
}

/// A modal of 300 by 200 points.
fn small(view: Value) -> AirshipLayout {
    let placement = json!({ "size": { "width": 300, "height": 200 } });
    layout(&modal(placement, json!({}), view))
}

/// 600 points of content that scroll over `layers`, so 400 are out of sight.
fn scrolling(layers: Value) -> AirshipLayout {
    let tall = sized(json!("100%"), json!(600), json!({ "type": "empty_view" }));
    small(json!({
        "type": "scroll_layout", "direction": "vertical",
        "view": list("vertical", vec![tall]), "backgrounds": layers,
    }))
}

/// Three pages over `layers`, so the pager can go 600 points.
fn paging(layers: Value) -> AirshipLayout {
    let pages = ["one", "two", "three"].map(|name| page(name, json!({})));
    small(tour(
        json!({ "backgrounds": layers }),
        pages.to_vec(),
        vec![],
    ))
}

/// Where the gradient is painted, from the top left of the panel: left, top,
/// width and height. Then the same for the part of the window it can show in.
fn layer(scene: &mut Scene, angle: f32) -> ([f32; 4], [f32; 4]) {
    let panel = scene.at("panel");
    let stop = |color: u32, at: f32| linear_color_stop(rgb(color), at);
    let fill = linear_gradient(angle, stop(0xFF0000, 0.), stop(0x0000FF, 1.));
    scene.cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        let quad = quads.iter().find(|quad| quad.background == fill);
        let quad = quad.expect("the gradient is painted");
        let from_panel = |bounds: gpui::Bounds<gpui::ScaledPixels>| {
            [
                bounds.origin.x.as_f32() / scale - f32::from(panel.origin.x),
                bounds.origin.y.as_f32() / scale - f32::from(panel.origin.y),
                bounds.size.width.as_f32() / scale,
                bounds.size.height.as_f32() / scale,
            ]
        };
        (
            from_panel(quad.bounds),
            from_panel(quad.content_mask.bounds),
        )
    })
}

const BOX: [f32; 4] = [0., 0., 300., 200.];

fn scroll_to(scene: &mut Scene, down: f32) {
    let middle = scene.at("panel").center();
    scene.wheel(middle, point(px(0.), px(-down)));
}

#[gpui::test]
fn a_layer_stays_while_the_content_scrolls(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, scrolling(json!([gradient(180., json!({}))])));
    scene.wait(0.5);
    assert_eq!(layer(&mut scene, 180.), (BOX, BOX));
    scroll_to(&mut scene, 50.);
    assert_eq!(layer(&mut scene, 180.), (BOX, BOX));
}

#[gpui::test]
fn a_layer_with_parallax_moves_by_its_part_of_the_scrolling(cx: &mut TestAppContext) {
    let layers = json!([gradient(180., moving(0.5))]);
    let mut scene = Scene::open(cx, scrolling(layers));
    scene.wait(0.5);
    // It goes half of the 400 points that the content goes, so it is 200 longer.
    assert_eq!(layer(&mut scene, 180.), ([0., 0., 300., 400.], BOX));
    scroll_to(&mut scene, 50.);
    assert_eq!(layer(&mut scene, 180.), ([0., -25., 300., 400.], BOX));
    scroll_to(&mut scene, 1000.);
    assert_eq!(
        layer(&mut scene, 180.),
        ([0., -200., 300., 400.], BOX),
        "at the end"
    );
}

#[gpui::test]
fn a_factor_of_one_moves_a_layer_with_the_content(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, scrolling(json!([gradient(180., moving(1.))])));
    scene.wait(0.5);
    assert_eq!(layer(&mut scene, 180.), ([0., 0., 300., 600.], BOX));
    scroll_to(&mut scene, 50.);
    assert_eq!(layer(&mut scene, 180.), ([0., -50., 300., 600.], BOX));
}

#[gpui::test]
fn a_factor_of_zero_pins_a_layer(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, scrolling(json!([gradient(180., moving(0.))])));
    scene.wait(0.5);
    scroll_to(&mut scene, 50.);
    assert_eq!(layer(&mut scene, 180.), (BOX, BOX));
}

#[gpui::test]
fn a_negative_factor_moves_a_layer_the_other_way(cx: &mut TestAppContext) {
    let layers = json!([gradient(180., moving(-0.5))]);
    let mut scene = Scene::open(cx, scrolling(layers));
    scene.wait(0.5);
    assert_eq!(layer(&mut scene, 180.), ([0., -200., 300., 400.], BOX));
    scroll_to(&mut scene, 50.);
    assert_eq!(layer(&mut scene, 180.), ([0., -175., 300., 400.], BOX));
}

#[gpui::test]
fn a_layer_of_a_pager_moves_with_its_pages(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, paging(json!([gradient(90., moving(0.5))])));
    scene.wait(0.5);
    // Half of the 600 points that the pages go.
    assert_eq!(layer(&mut scene, 90.), ([0., 0., 600., 200.], BOX));

    let middle = scene.at("panel").center();
    scene.start_drag(middle, point(px(-100.), px(0.)));
    assert_eq!(
        layer(&mut scene, 90.),
        ([-50., 0., 600., 200.], BOX),
        "under the finger"
    );
    scene.release(middle + point(px(-100.), px(0.)));
    scene.wait(1.);
    assert_eq!(
        layer(&mut scene, 90.),
        ([-150., 0., 600., 200.], BOX),
        "on the second page"
    );
}

#[gpui::test]
fn a_layer_of_a_pager_moves_the_other_way_from_right_to_left(cx: &mut TestAppContext) {
    let layers = json!([gradient(90., moving(0.5))]);
    let mut scene = Scene::with(cx, paging(layers), Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    scene.wait(0.5);
    assert_eq!(layer(&mut scene, 90.), ([-300., 0., 600., 200.], BOX));

    let middle = scene.at("panel").center();
    scene.start_drag(middle, point(px(100.), px(0.)));
    assert_eq!(layer(&mut scene, 90.), ([-250., 0., 600., 200.], BOX));
}

/// A scene in a place of the app, which is 600 by 400 points at first.
fn in_app(view: Value) -> AirshipLayout {
    layout(&embedded(
        json!({ "width": "100%", "height": "100%" }),
        view,
    ))
}

#[gpui::test]
fn a_layer_has_the_length_for_a_pager_that_got_narrower(cx: &mut TestAppContext) {
    let pages = ["one", "two", "three"].map(|name| page(name, json!({})));
    let layers = json!([gradient(90., moving(0.5))]);
    let pager = tour(json!({ "backgrounds": layers }), pages.to_vec(), vec![]);
    let mut scene = Scene::open(cx, in_app(pager));
    scene.wait(0.5);
    assert_eq!(layer(&mut scene, 90.).0, [0., 0., 1200., 400.]);

    scene.resize_slot(400., 300.);
    scene.wait(0.1);
    assert_eq!(layer(&mut scene, 90.).0, [0., 0., 800., 300.]);
}

/// A button that makes `view` show.
fn shown_by_button(view: Value) -> (Value, Value) {
    let button = setter("grow", "more", json!(true));
    (button, visible_when(view, "more", json!(true)))
}

#[gpui::test]
fn a_layer_gets_longer_when_there_is_more_to_scroll(cx: &mut TestAppContext) {
    let (button, more) = shown_by_button(json!({ "type": "empty_view" }));
    let items = vec![
        sized(json!("100%"), json!(100), button),
        sized(json!("100%"), json!(700), more),
    ];
    let view = json!({
        "type": "scroll_layout", "direction": "vertical", "view": list("vertical", items),
        "backgrounds": [gradient(180., moving(0.5))],
    });
    let mut scene = Scene::open(cx, small(with_state(view)));
    scene.wait(0.5);
    assert_eq!(layer(&mut scene, 180.).0, BOX);

    scene.click("grow");
    scene.wait(0.1);
    // Half of the 600 points that are out of sight now.
    assert_eq!(layer(&mut scene, 180.).0, [0., 0., 300., 500.]);
}

#[gpui::test]
fn a_layer_has_the_length_for_a_pager_that_lost_room_to_a_neighbour(cx: &mut TestAppContext) {
    let (button, more) = shown_by_button(json!({ "type": "empty_view" }));
    let pages = ["one", "two", "three"].map(|name| page(name, json!({})));
    let pager = json!({
        "type": "pager", "items": pages, "backgrounds": [gradient(90., moving(0.5))],
    });
    let row = list(
        "horizontal",
        vec![
            sized(json!(100), json!("100%"), more),
            sized(json!("100%"), json!("100%"), pager),
        ],
    );
    let items = vec![
        sized(json!("100%"), json!(50), button),
        sized(json!("100%"), json!(150), row),
    ];
    let view = json!({
        "type": "pager_controller", "identifier": "tour", "view": list("vertical", items),
    });
    let mut scene = Scene::open(cx, small(with_state(view)));
    scene.wait(0.5);
    assert_eq!(scene.at("pages").size.width, px(300.));
    assert_eq!(layer(&mut scene, 90.).0[2], 600.);

    scene.click("grow");
    scene.wait(0.1);
    let width = f32::from(scene.at("pages").size.width);
    assert!(width < 300., "the pager is narrower, at {width}");
    assert_eq!(layer(&mut scene, 90.).0[2], width * 2.);
}

/// The colour that shows in the middle of the panel, once it is there.
fn seen(scene: &mut Scene) -> Option<Background> {
    scene.wait(0.5);
    let middle = scene.at("panel").center();
    scene.fill_at(middle)
}

fn boxed(layers: Value) -> AirshipLayout {
    small(json!({ "type": "container", "items": [], "backgrounds": layers }))
}

/// What shows of an orange layer with this blend mode over a grey one.
fn orange_over_grey(cx: &mut TestAppContext, mode: &str) -> Option<Background> {
    let layers = [
        color("#808080", json!({})),
        color("#FF8040", json!({ "blend_mode": mode })),
    ];
    seen(&mut Scene::open(cx, boxed(json!(layers))))
}

#[gpui::test]
fn a_layer_that_multiplies_darkens_what_is_below(cx: &mut TestAppContext) {
    assert_eq!(orange_over_grey(cx, "multiply"), Some(rgb(0x804020).into()));
}

#[gpui::test]
fn a_layer_that_screens_lightens_what_is_below(cx: &mut TestAppContext) {
    assert_eq!(orange_over_grey(cx, "screen"), Some(rgb(0xFFC0A0).into()));
}

#[gpui::test]
fn a_layer_can_show_how_far_it_is_from_what_is_below(cx: &mut TestAppContext) {
    assert_eq!(
        orange_over_grey(cx, "difference"),
        Some(rgb(0x7F0040).into())
    );
}

#[gpui::test]
fn a_layer_without_a_blend_mode_covers_what_is_below(cx: &mut TestAppContext) {
    assert_eq!(orange_over_grey(cx, "normal"), Some(rgb(0xFF8040).into()));
}

#[gpui::test]
fn the_first_layer_has_nothing_to_mix_with(cx: &mut TestAppContext) {
    // Not even with the colour of the view itself.
    let view = json!({
        "type": "container", "items": [], "background_color": hex("#808080"),
        "backgrounds": [color("#FF8040", json!({ "blend_mode": "multiply" }))],
    });
    let mut scene = Scene::open(cx, small(view));
    assert_eq!(seen(&mut scene), Some(rgb(0xFF8040).into()));
}

#[gpui::test]
fn a_layer_that_is_partly_clear_mixes_in_part(cx: &mut TestAppContext) {
    let layers = [
        color("#808080", json!({})),
        color(
            "#FF8040",
            json!({ "blend_mode": "multiply", "opacity": 0.5 }),
        ),
    ];
    let mut scene = Scene::open(cx, boxed(json!(layers)));
    // Halfway between the grey and what multiply makes of it.
    assert_eq!(seen(&mut scene), Some(rgb(0x806050).into()));
}
