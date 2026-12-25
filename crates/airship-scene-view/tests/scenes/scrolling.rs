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

/// A browser has nothing to scroll to in content without a height.
#[gpui::test]
fn a_row_without_a_height_has_no_bar(cx: &mut TestAppContext) {
    let height_of = |cx: &mut TestAppContext, height: Value| {
        let part = || sized(json!(200), height.clone(), empty("#00FF00"));
        let row = list("horizontal", vec![part(), part(), part()]);
        let row = json!({ "type": "scroll_layout", "direction": "horizontal", "view": row });
        let row = sized(json!("100%"), json!("auto"), row);
        let mut scene = Scene::settled(cx, around(list("vertical", vec![row])));
        let height = f32::from(scene.at("scroll").size.height);
        (height, scene.has("scrollbar"))
    };
    assert_eq!(height_of(cx, json!("100%")), (0., false));
    assert_eq!(height_of(cx, json!(40)), (55., true));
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

/// A browser counts from the right there, also when the content gets longer.
#[gpui::test]
fn a_row_begins_at_its_right_end_where_text_runs_from_right_to_left(cx: &mut TestAppContext) {
    let content = list(
        "horizontal",
        vec![
            sized(json!(100), json!(120), empty("#00FF00")),
            sized(json!(900), json!(120), empty("#0000FF")),
            sized(
                json!(200),
                json!(120),
                visible_when(empty("#FF0000"), "more", json!(true)),
            ),
        ],
    );
    let content = merged(content, json!({ "identifier": "content" }));
    let row = json!({ "type": "scroll_layout", "direction": "horizontal", "view": content });
    let row = sized(json!("100%"), json!(200), row);
    let button = sized(
        json!("100%"),
        json!(40),
        setter("more", "more", json!(true)),
    );
    let view = with_state(list("vertical", vec![row, button]));
    let mut scene = Scene::with(cx, around(view), Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    scene.wait(0.5);
    let left = |scene: &mut Scene| scene.boxes("scroll", GREEN)[0][0];
    assert_eq!(left(&mut scene), 332.);
    scene.click("more");
    scene.wait(0.5);
    assert_eq!(left(&mut scene), 332., "with more at the left end");

    let middle = scene.at("scroll").center();
    scene.wheel(middle, point(px(-50.), px(0.)));
    assert_eq!(left(&mut scene), 332.);
    scene.wheel(middle, point(px(50.), px(0.)));
    assert_eq!(left(&mut scene), 382.);
}

/// Presses the keys and waits until the content rests.
fn gone_after(scene: &mut Scene, keys: &'static str) -> f32 {
    scene.press(keys);
    scene.wait(0.2);
    gone(scene)
}

#[gpui::test]
fn a_page_is_seven_eighths_of_the_area(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, modal(2000.));
    scene.press("tab");
    let steps = [
        ("pagedown", 256.),
        ("space", 512.),
        ("shift-space", 256.),
        ("alt-down", 512.),
        ("alt-up", 256.),
        ("pageup", 0.),
        ("down", 40.),
        ("up", 0.),
        ("end", 1707.),
        ("home", 0.),
        ("ctrl-end", 1707.),
        ("ctrl-home", 0.),
        ("left", 0.),
        ("right", 0.),
        ("ctrl-down", 0.),
        ("ctrl-space", 0.),
    ];
    for (key, expected) in steps {
        assert_eq!(gone_after(&mut scene, key), expected, "{key}");
    }
}

#[gpui::test]
fn a_key_moves_the_content_for_150_milliseconds(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, modal(2000.));
    scene.press("tab down");
    scene.wait(0.075);
    assert_eq!(gone(&mut scene).round(), 20.);
    scene.press("down down");
    scene.wait(0.1);
    let on_its_way = gone(&mut scene);
    assert!((60. ..120.).contains(&on_its_way), "{on_its_way}");
    scene.wait(0.05);
    assert_eq!(gone(&mut scene), 120.);
}

#[gpui::test]
fn space_belongs_to_the_control_that_has_the_focus(cx: &mut TestAppContext) {
    const LINK: &str = "[terms](https://example.com/terms)";
    let row = |height, view| sized(json!("100%"), height, view);
    let content = list(
        "vertical",
        vec![
            row(json!("auto"), label(LINK)),
            row(json!(20), button("save", json!({}))),
            row(json!("auto"), text_input("name", "text", json!({}))),
            row(json!(2000), empty("#00FF00")),
        ],
    );
    let content = merged(content, json!({ "identifier": "content" }));
    let view = json!({ "type": "scroll_layout", "direction": "vertical", "view": content });
    let area = list("vertical", vec![row(json!(293), view)]);
    let mut scene = Scene::settled(cx, around(merged(form(vec![]), json!({ "view": area }))));

    scene.press("tab");
    assert_eq!(gone_after(&mut scene, "space"), 256., "on a link");
    assert_eq!(scene.urls(), [""; 0]);
    assert_eq!(gone_after(&mut scene, "home"), 0.);
    scene.press("enter");
    assert_eq!(scene.urls(), ["https://example.com/terms"]);

    scene.press("tab");
    assert_eq!(gone_after(&mut scene, "space"), 0., "on a button");
    assert_eq!(gone_after(&mut scene, "down"), 40., "on a button");
    assert_eq!(gone_after(&mut scene, "up"), 0.);

    scene.press("tab");
    for key in ["space", "down", "home"] {
        assert_eq!(gone_after(&mut scene, key), 0., "{key} in a text");
    }
    assert_eq!(gone_after(&mut scene, "pagedown"), 0., "to the end");
    assert_eq!(gone_after(&mut scene, "pagedown"), 256., "at the end");
}

/// Windows sends three lines for a notch, unless the user has set another number.
#[gpui::test]
fn a_notch_of_the_wheel_scrolls_100_pixels(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, modal(2000.));
    let middle = scene.at("scroll").center();
    scene.wheel_lines(middle, point(0., -3.));
    assert!(gone(&mut scene) < 100., "it glides");
    scene.wheel_lines(middle, point(0., -3.));
    scene.wait(0.2);
    assert_eq!(gone(&mut scene).round(), 200., "two notches in a row");
    scene.wheel_lines(middle, point(0., 3.));
    scene.wait(0.2);
    assert_eq!(gone(&mut scene).round(), 100.);

    scene.wheel(middle, point(px(0.), px(-7.)));
    assert_eq!(
        gone(&mut scene).round(),
        107.,
        "a trackpad counts in pixels"
    );
}

/// A point on the bar, `along` pixels below its top.
fn on_bar(scene: &mut Scene, along: f32) -> gpui::Point<gpui::Pixels> {
    scene.at("scrollbar").origin + point(px(7.), px(along))
}

#[gpui::test]
fn a_click_on_the_lower_arrow_scrolls_40_pixels(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, modal(2000.));
    let lower = on_bar(&mut scene, 285.);
    scene.click_at(lower);
    scene.wait(0.15);
    assert_eq!(gone(&mut scene), 40.);
    let upper = on_bar(&mut scene, 5.);
    scene.click_at(upper);
    scene.wait(0.15);
    assert_eq!(gone(&mut scene), 0.);
    assert_eq!(gone_after(&mut scene, "space"), 256., "it has the focus");
}

#[gpui::test]
fn a_button_that_is_held_scrolls_on(cx: &mut TestAppContext) {
    let nowhere = point(px(0.), px(0.));
    let mut scene = Scene::settled(cx, modal(2000.));
    let lower = on_bar(&mut scene, 285.);
    scene.start_drag(lower, nowhere);
    scene.wait(0.2);
    assert_eq!(gone(&mut scene), 40.);
    scene.wait(0.55);
    let held = gone(&mut scene);
    assert!((440. ..=480.).contains(&held), "{held}");
    scene.release(lower);
    let released = gone(&mut scene);
    scene.wait(0.3);
    assert_eq!(gone(&mut scene), released);
}

#[gpui::test]
fn a_click_on_the_track_scrolls_a_page(cx: &mut TestAppContext) {
    let nowhere = point(px(0.), px(0.));
    let mut scene = Scene::settled(cx, modal(2000.));
    let track = on_bar(&mut scene, 200.);
    scene.click_at(track);
    scene.wait(0.15);
    assert_eq!(gone(&mut scene), 256.);

    scene.start_drag(track, nowhere);
    scene.wait(2.);
    let thumb = scene.boxes("scrollbar", 0x636363)[0];
    let [_, top, _, height] = thumb;
    assert!((top..=top + height).contains(&200.), "{thumb:?}");
    assert!(gone(&mut scene) < 1707.);
    scene.release(track);
}

#[gpui::test]
fn the_thumb_follows_the_pointer(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, modal(2000.));
    let thumb = on_bar(&mut scene, 30.);
    scene.start_drag(thumb, point(px(0.), px(50.)));
    // The track is 257 pixels long and the thumb 37.65.
    let expected = f32::round(50. * 1707. / (257. - 257. * 293. / 2000.));
    assert_eq!(gone(&mut scene).round(), expected);

    let far = thumb + point(px(-200.), px(50.));
    let left = Some(gpui::MouseButton::Left);
    let none = gpui::Modifiers::none();
    scene.cx.simulate_mouse_move(far, left, none);
    assert_eq!(gone(&mut scene), 0., "far beside the bar");
    let near = thumb + point(px(-100.), px(50.));
    scene.cx.simulate_mouse_move(near, left, none);
    assert_eq!(gone(&mut scene).round(), expected);
    scene.release(near);
    scene.hover(thumb);
    assert_eq!(gone(&mut scene).round(), expected);
}

#[gpui::test]
fn the_thumb_gets_darker_under_the_pointer(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, modal(2000.));
    let thumb = on_bar(&mut scene, 30.);
    scene.hover(thumb);
    assert_eq!(scene.boxes("scrollbar", 0x636363).len(), 1);
    assert_eq!(scene.boxes("scrollbar", 0x8b8b8b).len(), 0);
    let track = on_bar(&mut scene, 200.);
    scene.hover(track);
    assert_eq!(scene.boxes("scrollbar", 0x636363).len(), 0);
}

#[gpui::test]
fn an_area_that_shows_all_is_a_tab_stop(cx: &mut TestAppContext) {
    let content = column(vec![button("first", json!({}))]);
    let view = json!({ "type": "scroll_layout", "direction": "vertical", "view": content });
    let mut scene = Scene::settled(cx, around(view));
    assert_ne!(scene.focused(), "first label");
    scene.press("tab");
    assert_eq!(scene.focused(), "first label");
}

/// An area of 200 points inside one of 293.
fn nested(direction: &str, inner: Value) -> airship_layout::model::AirshipLayout {
    let inner = json!({ "type": "scroll_layout", "direction": direction, "view": inner });
    let content = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(200), inner),
            sized(json!("100%"), json!(1000), empty("#0000FF")),
        ],
    );
    let content = merged(content, json!({ "identifier": "content" }));
    around(json!({ "type": "scroll_layout", "direction": "vertical", "view": content }))
}

/// How far the outer and the inner content are scrolled after each turn of a
/// wheel over the inner area.
fn wheel_inside(scene: &mut Scene, turns: &[(f32, f32)]) -> Vec<[f32; 2]> {
    let outer = scene.at("content").origin;
    let inner = scene.at("inside").origin;
    let at = outer + point(px(50.), px(20.));
    let turns = turns.iter().map(|(x, y)| {
        scene.wheel(at, point(px(*x), px(*y)));
        let gone = outer - scene.at("content").origin;
        let inside = inner - scene.at("inside").origin - gone;
        [gone.y.into(), (inside.x + inside.y).into()]
    });
    turns.collect()
}

#[gpui::test]
fn an_inner_area_scrolls_before_the_outer_one(cx: &mut TestAppContext) {
    let tall = list(
        "vertical",
        vec![sized(json!("100%"), json!(260), empty("#00FF00"))],
    );
    let tall = merged(tall, json!({ "identifier": "inside" }));
    let mut scene = Scene::settled(cx, nested("vertical", tall));
    let seen = wheel_inside(&mut scene, &[(0., -40.), (0., -40.), (0., -40.), (0., 40.)]);
    assert_eq!(seen, [[0., 40.], [0., 60.], [40., 60.], [40., 20.]]);
}

#[gpui::test]
fn a_row_leaves_the_wheel_to_the_area_around_it(cx: &mut TestAppContext) {
    let wide = list(
        "horizontal",
        vec![sized(json!(900), json!("100%"), empty("#00FF00"))],
    );
    let wide = merged(wide, json!({ "identifier": "inside" }));
    let mut scene = Scene::settled(cx, nested("horizontal", wide));
    let seen = wheel_inside(
        &mut scene,
        &[(0., -40.), (-30., 0.), (-900., 0.), (-30., 0.)],
    );
    assert_eq!(seen, [[40., 0.], [40., 30.], [40., 483.], [40., 483.]]);
}

/// Each of `views` at its height, below 500 points of nothing.
fn far_apart(views: Vec<(f64, Value)>) -> airship_layout::model::AirshipLayout {
    let gap = || sized(json!("100%"), json!(500), empty("#00FF00"));
    let views = views.into_iter();
    let mut items: Vec<_> = views
        .flat_map(|(height, view)| [gap(), sized(json!("100%"), json!(height), view)])
        .collect();
    items.push(gap());
    let content = merged(list("vertical", items), json!({ "identifier": "content" }));
    let view = json!({ "type": "scroll_layout", "direction": "vertical", "view": content });
    let area = list("vertical", vec![sized(json!("100%"), json!(293), view)]);
    around(merged(form(vec![]), json!({ "view": area })))
}

fn scroll_to(scene: &mut Scene, wanted: f32) {
    let middle = scene.at("scroll").center();
    let by = gone(scene) - wanted;
    scene.wheel(middle, point(px(0.), px(by)));
    assert_eq!(gone(scene), wanted);
}

#[gpui::test]
fn a_control_that_gets_the_focus_comes_into_view(cx: &mut TestAppContext) {
    let button = |name| button(name, json!({}));
    let views = vec![
        (40., button("one")),
        (40., button("two")),
        (500., button("high")),
    ];
    let mut scene = Scene::settled(cx, far_apart(views));
    let mut gone_after = |from: Option<f32>, keys| {
        if let Some(from) = from {
            scroll_to(&mut scene, from);
        }
        scene.press(keys);
        scene.wait(0.1);
        gone(&mut scene)
    };
    let to_two = "shift-tab tab";
    assert_eq!(gone_after(None, "tab"), 373.5, "hidden");
    assert_eq!(gone_after(Some(767.), "tab"), 787., "half below");
    assert_eq!(
        gone_after(Some(800.), to_two),
        913.5,
        "after the one before"
    );
    assert_eq!(gone_after(Some(520.), "shift-tab"), 500., "half above");
    assert_eq!(gone_after(Some(1030.), "tab"), 1030., "in view");
    assert_eq!(
        gone_after(Some(1330.), "tab"),
        1580.,
        "higher than the area"
    );
    assert_eq!(gone_after(Some(0.), "a"), 0., "only when it gets the focus");
}

#[gpui::test]
fn every_kind_of_control_comes_into_view(cx: &mut TestAppContext) {
    let views = vec![
        (40., text_input("name", "text", json!({}))),
        (
            40.,
            json!({
                "type": "dropdown_input", "identifier": "size", "place_holder": "Pick one",
                "text_appearance": { "font_size": 14, "color": hex("#000000") },
                "options": { "type": "default", "options": [
                    { "reporting_value": "s", "label": "Small" },
                ] },
            }),
        ),
        (40., label("[terms](https://example.com/terms)")),
    ];
    let mut scene = Scene::settled(cx, far_apart(views));
    for middle in [520., 1060., 1600.] {
        scene.press("tab");
        scene.wait(0.1);
        let shown = gone(&mut scene) + 293. / 2.;
        assert!((shown - middle).abs() < 20., "{shown} for {middle}");
    }
}

#[gpui::test]
fn two_nested_areas_bring_a_control_into_view(cx: &mut TestAppContext) {
    let space = |height| sized(json!("100%"), json!(height), empty("#00FF00"));
    let inner = list(
        "vertical",
        vec![
            space(400),
            sized(json!("100%"), json!(40), button("deep", json!({}))),
            space(400),
        ],
    );
    let inner = merged(inner, json!({ "identifier": "inside" }));
    let inner = json!({ "type": "scroll_layout", "direction": "vertical", "view": inner });
    let content = list(
        "vertical",
        vec![
            space(1000),
            sized(json!("100%"), json!(200), inner),
            space(1000),
        ],
    );
    let content = merged(content, json!({ "identifier": "content" }));
    let view = json!({ "type": "scroll_layout", "direction": "vertical", "view": content });
    let mut scene = Scene::settled(cx, around(view));
    let top = scene.at("content").top();
    scene.press("tab");
    scene.wait(0.1);
    let gone = top - scene.at("content").top();
    assert_eq!(gone, px(953.5), "the inner area itself");
    scene.press("tab");
    scene.wait(0.1);
    assert_eq!(top - scene.at("content").top(), gone);
    let inside = scene.at("content").top() + px(1000.) - scene.at("inside").top();
    assert_eq!(inside, px(320.));
}
