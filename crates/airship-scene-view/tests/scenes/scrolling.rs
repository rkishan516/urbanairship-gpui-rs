//! Scroll layouts, and what a user does with their scroll bars.

use airship_layout::environment::LayoutDirection;
use airship_scene_view::{HostStyle, ScrollbarColors, ScrollbarWidth};
use gpui::{Bounds, TestAppContext, point, px, rgb, size};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, Scene, layout};

const GREEN: u32 = 0x00FF00;

/// A modal of 432 by 293 points that scrolls through `height` points.
fn modal(height: f64) -> airship_layout::model::AirshipLayout {
    let content = list(
        "vertical",
        vec![sized(json!("100%"), json!(height), empty("#00FF00"))],
    );
    let content = merged(content, json!({ "identifier": "content" }));
    around(json!({ "type": "scroll_layout", "direction": "vertical", "view": content }))
}

fn around(view: Value) -> airship_layout::model::AirshipLayout {
    layout(&json!({
        "version": 1,
        "presentation": {
            "type": "modal",
            "default_placement": { "size": { "width": 432, "height": 293 } },
        },
        "view": view,
    }))
}

/// How far the content is scrolled.
fn gone(scene: &mut Scene) -> f32 {
    (scene.at("scroll").top() - scene.at("content").top()).into()
}

fn width_of_content(scene: &mut Scene) -> f32 {
    scene.boxes("scroll", GREEN)[0][2]
}

#[gpui::test]
fn a_scroll_layout_gives_its_bar_15_pixels(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, modal(319.));
    assert_eq!(width_of_content(&mut scene), 417.);
    let area = scene.at("scroll");
    let bar = Bounds::new(
        area.top_right() - point(px(15.), px(0.)),
        size(px(15.), px(293.)),
    );
    assert_eq!(scene.at("scrollbar"), bar);
    assert_eq!(scene.boxes("scrollbar", 0xfcfcfc), [[0., 0., 15., 293.]]);
    let thumb = scene.boxes("scrollbar", 0x8b8b8b);
    let [left, top, width, height] = thumb[0];
    assert_eq!([left, top, width], [3., 18., 9.]);
    assert!((235. ..=237.).contains(&height), "{height}");
}

#[gpui::test]
fn a_scroll_layout_that_shows_all_has_no_bar(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, modal(290.));
    assert_eq!(width_of_content(&mut scene), 432.);
    assert!(!scene.has("scrollbar"));
}

fn restyle(scene: &mut Scene, style: HostStyle) {
    scene.host.host_style.set(style);
    scene.view.update(scene.cx, |_, cx| cx.notify());
    scene.cx.run_until_parked();
}

#[gpui::test]
fn the_app_decides_how_the_bar_looks(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, modal(319.));
    let colors = ScrollbarColors {
        thumb: rgb(0x336699).into(),
        track: rgb(0xEEDDCC).into(),
    };
    let thin = HostStyle {
        scrollbar_width: ScrollbarWidth::Thin,
        scrollbar_colors: Some(colors),
        ..HostStyle::default()
    };
    restyle(&mut scene, thin);
    assert_eq!(width_of_content(&mut scene), 422.);
    assert_eq!(scene.boxes("scrollbar", 0xeeddcc), [[0., 0., 10., 293.]]);
    let [left, top, width, _] = scene.boxes("scrollbar", 0x336699)[0];
    assert_eq!([left, top, width], [2., 12., 6.]);

    let none = HostStyle {
        scrollbar_width: ScrollbarWidth::None,
        ..HostStyle::default()
    };
    restyle(&mut scene, none);
    assert_eq!(width_of_content(&mut scene), 432.);
    assert!(!scene.has("scrollbar"));
    let middle = scene.at("scroll").center();
    scene.wheel(middle, point(px(0.), px(-10.)));
    assert_eq!(gone(&mut scene), 10.);
}

#[gpui::test]
fn text_wraps_again_beside_the_bar(cx: &mut TestAppContext) {
    let text = "a ".repeat(2000);
    let content = merged(
        column(vec![label(&text)]),
        json!({ "identifier": "content" }),
    );
    let view = json!({ "type": "scroll_layout", "direction": "vertical", "view": content });
    let mut scene = Scene::settled(cx, around(view));
    let narrow = scene.at("content").size;
    let none = HostStyle {
        scrollbar_width: ScrollbarWidth::None,
        ..HostStyle::default()
    };
    restyle(&mut scene, none);
    let wide = scene.at("content").size;
    assert!(narrow.height > wide.height, "{narrow:?} {wide:?}");
}

#[gpui::test]
fn the_bar_of_a_row_lies_below_it(cx: &mut TestAppContext) {
    let row = |width: i32| {
        let content = list(
            "horizontal",
            vec![sized(json!(width), json!(120), empty("#00FF00"))],
        );
        column(vec![
            json!({ "type": "scroll_layout", "direction": "horizontal", "view": content }),
        ])
    };
    let mut scene = Scene::settled(cx, around(row(1200)));
    let area = scene.at("scroll");
    assert_eq!(area.size, size(px(432.), px(135.)));
    let bar = Bounds::new(
        area.bottom_left() - point(px(0.), px(15.)),
        size(px(432.), px(15.)),
    );
    assert_eq!(scene.at("scrollbar"), bar);
    assert_eq!(scene.boxes("scroll", GREEN), [[0., 0., 432., 120.]]);
}

#[gpui::test]
fn the_bar_is_on_the_left_where_text_runs_from_right_to_left(cx: &mut TestAppContext) {
    let mut scene = Scene::with(cx, modal(319.), Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    scene.wait(0.5);
    assert_eq!(scene.at("scrollbar").left(), scene.at("scroll").left());
    assert_eq!(scene.boxes("scroll", GREEN), [[15., 0., 417., 293.]]);
}
