//! Scenes with views that lack something. What the Web SDK 2.25.2 does with each of them was
//! measured: it shows the view, leaves its place empty, or shows nothing of the scene.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use airship_layout::environment::{Environment, Extent};
use airship_layout::model::{
    AirshipLayout, BackgroundFill, ButtonContent, ButtonImage, LayoutColor, MediaFit, Rgba,
    TextAppearance, TextInputType, ToggleStyle, View, ViewKind,
};
use airship_layout::scene::{SceneEvent, SceneState};
use serde_json::{Value, json};
use support::form::checkbox;
use support::stage::{black, button, column, find, key_equals, label, setter, with_state};

fn read(view: Value) -> AirshipLayout {
    AirshipLayout::from_value(json!({
        "version": 1,
        "presentation": {
            "type": "modal",
            "default_placement": { "size": { "width": "100%", "height": "100%" } },
        },
        "view": view,
    }))
    .unwrap()
}

fn without(mut view: Value, key: &str) -> Value {
    view.as_object_mut().unwrap().remove(key).unwrap();
    view
}

fn with(mut view: Value, key: &str, value: Value) -> Value {
    view[key] = value;
    view
}

fn media() -> Value {
    json!({
        "type": "media", "media_type": "image", "media_fit": "center_inside",
        "url": "https://example.com/a.png",
    })
}

fn input() -> Value {
    json!({
        "type": "text_input", "identifier": "name", "input_type": "text",
        "text_appearance": { "font_size": 14, "color": black(), "alignment": "start" },
    })
}

fn icon_button(icon: &str) -> Value {
    let icon = json!({ "type": "icon", "icon": icon, "color": black() });
    json!({ "type": "image_button", "identifier": "close", "image": icon })
}

fn words() -> Value {
    label("Beside", json!({}))
}

fn view(layout: &AirshipLayout) -> &View {
    assert_eq!(layout.unsupported_views(), Vec::<&_>::new());
    &layout.view
}

#[test]
fn a_view_that_the_web_shows_is_read() {
    for input in [
        without(input(), "input_type"),
        with(input(), "input_type", json!("colour")),
    ] {
        let layout = read(input);
        let ViewKind::TextInput(input) = &view(&layout).kind else {
            panic!()
        };
        assert_eq!(input.input_type, TextInputType::Text);
    }
    let nameless = read(without(button("send", json!({})), "identifier"));
    let ViewKind::Button(button) = &view(&nameless).kind else {
        panic!()
    };
    assert_eq!(button.identifier, "");
    let choice = without(checkbox("a"), "reporting_value");
    let choices = json!({ "type": "checkbox_controller", "view": column(vec![choice]) });
    view(&read(choices));
}

#[test]
fn the_label_of_a_button_can_be_any_view() {
    let label = |label: Value| {
        let button = json!({ "type": "label_button", "identifier": "it", "label": label });
        let layout = read(column(vec![words(), button]));
        assert_eq!(layout.stopping_views(), Vec::<&_>::new());
        let ViewKind::LinearLayout(rows) = &layout.view.kind else {
            panic!()
        };
        let ViewKind::Button(button) = &rows.items[1].view.kind else {
            panic!("{:?}", rows.items[1].view.kind)
        };
        button.content.view().unwrap().kind.clone()
    };
    assert!(matches!(
        label(json!({ "type": "empty_view" })),
        ViewKind::Empty
    ));
    assert!(matches!(
        label(column(vec![words()])),
        ViewKind::LinearLayout(_)
    ));
    assert!(matches!(
        label(without(words(), "type")),
        ViewKind::Label(_)
    ));
    for nothing in [
        json!({}),
        json!("Send"),
        with(words(), "type", json!("hologram")),
    ] {
        assert!(matches!(label(nothing), ViewKind::Unsupported(_)));
    }
}

/// The Web SDK shows it, with nothing in it.
#[test]
fn a_button_with_an_unreadable_label_is_not_blank() {
    let button = |label| json!({ "type": "label_button", "identifier": "it", "label": label });
    assert!(!stops(button(json!({}))));
    assert!(stops(button(json!(null))));
    assert!(stops(button(column(vec![without(words(), "text")]))));
}

/// Measured with a picture of 40x20 in a box of 200x200: without a fit all of it shows, with one
/// that the Web SDK does not know it is pulled over the whole box.
#[test]
fn a_picture_needs_no_fit() {
    let on_its_own = |picture| match &view(&read(picture)).kind {
        ViewKind::Media(media) => media.media_fit,
        other => panic!("{other:?}"),
    };
    let in_a_button = |mut picture: Value| {
        picture["type"] = "url".into();
        let button = json!({ "type": "image_button", "identifier": "it", "image": picture });
        match &view(&read(button)).kind {
            ViewKind::Button(button) => match &button.content {
                ButtonContent::Image {
                    image: ButtonImage::Url(image),
                    ..
                } => image.media_fit,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    };
    let behind = |mut picture: Value| {
        picture["type"] = "media".into();
        let button = json!({
            "type": "button_layout", "identifier": "it", "view": words(), "backgrounds": [picture],
        });
        match &view(&read(button)).kind {
            ViewKind::Button(button) => match &button.content {
                ButtonContent::Layout { backgrounds, .. } => match &backgrounds[0].fill {
                    BackgroundFill::Media(media) => media.media_fit,
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    };
    let places: [&dyn Fn(Value) -> MediaFit; 3] = [&on_its_own, &in_a_button, &behind];
    for fit in places {
        assert_eq!(fit(without(media(), "media_fit")), MediaFit::CenterInside);
        assert_eq!(
            fit(with(media(), "media_fit", json!(null))),
            MediaFit::Stretch
        );
        assert_eq!(
            fit(with(media(), "media_fit", json!("odd"))),
            MediaFit::Stretch
        );
        assert_eq!(
            fit(with(media(), "media_fit", json!("center_crop"))),
            MediaFit::CenterCrop
        );
    }
}

#[test]
fn a_button_with_an_unknown_icon_stays_a_button() {
    let layout = read(icon_button("hologram"));
    let ViewKind::Button(button) = &view(&layout).kind else {
        panic!()
    };
    assert_eq!(button.identifier, "close");
    assert!(matches!(&button.content, ButtonContent::Stack { items, .. } if items.is_empty()));
    let known = read(icon_button("close"));
    let ViewKind::Button(button) = &view(&known).kind else {
        panic!()
    };
    assert!(matches!(button.content, ButtonContent::Image { .. }));
}

#[test]
fn a_picture_that_cannot_be_read_leaves_its_view_empty() {
    let color = black();
    for picture in [
        json!({ "type": "icon", "color": color }),
        json!({ "type": "icon", "icon": null, "color": color }),
        json!({ "icon": "close", "color": color }),
        json!({ "type": "hologram" }),
        json!({ "type": "url" }),
    ] {
        let layout = read(with(icon_button("close"), "image", picture.clone()));
        let ViewKind::Button(button) = &view(&layout).kind else {
            panic!("{picture}")
        };
        assert!(
            matches!(&button.content, ButtonContent::Stack { items, .. } if items.is_empty()),
            "{picture}"
        );
    }
    for icon in [
        json!(null),
        json!({}),
        json!({ "icon": "hologram", "color": color }),
    ] {
        let layout = read(json!({ "type": "icon_view", "icon": icon }));
        assert_eq!(view(&layout).kind, ViewKind::Empty, "{icon}");
    }
}

#[test]
fn a_part_without_a_colour_is_not_painted() {
    for color in [None, Some(json!(null))] {
        let mut icon = json!({ "type": "icon", "icon": "close" });
        let mut colors = json!({ "on": black() });
        if let Some(color) = color {
            icon["color"] = color.clone();
            colors["off"] = color;
        }
        let layout = read(json!({ "type": "icon_view", "icon": icon }));
        let ViewKind::IconView(shown) = &view(&layout).kind else {
            panic!()
        };
        assert_eq!(shown.icon.color, LayoutColor::from(Rgba::TRANSPARENT));
        let switch = json!({
            "type": "toggle", "identifier": "it",
            "style": { "type": "switch", "toggle_colors": colors },
        });
        let layout = read(switch);
        let ViewKind::Toggle(toggle) = &view(&layout).kind else {
            panic!()
        };
        let ToggleStyle::Switch { toggle_colors } = &toggle.style else {
            panic!()
        };
        assert_eq!(toggle_colors.off, LayoutColor::from(Rgba::TRANSPARENT));
        assert_ne!(toggle_colors.on, toggle_colors.off);
    }
}

#[test]
fn a_view_that_the_web_leaves_out_keeps_its_neighbours() {
    for (view, reason) in [
        (without(media(), "media_type"), "unknown media type"),
        (
            with(media(), "media_type", json!("hologram")),
            "unknown media type hologram",
        ),
        (
            json!({ "type": "pager_indicator", "spacing": 4 }),
            "the indicator has no bindings",
        ),
        (
            json!({ "type": "pager_indicator", "bindings": { "selected": {} } }),
            "the indicator has no bindings",
        ),
        (
            json!({ "type": "custom_view" }),
            "the custom view has no name",
        ),
    ] {
        let layout = read(column(vec![words(), view]));
        let left_out = layout.unsupported_views();
        assert_eq!(left_out.len(), 1);
        assert_eq!(left_out[0].reason, reason);
        assert!(!left_out[0].is_known, "{reason}");
        assert_eq!(layout.stopping_views(), Vec::<&_>::new());
    }
}

#[test]
fn a_view_without_which_the_web_shows_nothing_stops_the_scene() {
    let item =
        |item: Value| json!({ "type": "linear_layout", "direction": "vertical", "items": [item] });
    let size = || json!({ "width": "100%", "height": "auto" });
    let around = |kind: &str, extra: Value| {
        let good = json!({ "size": size(), "identifier": "good", "view": words() });
        let bad = without(good.clone(), "view");
        let mut view = json!({ "type": kind, "identifier": "it", "items": [good, bad] });
        for (key, value) in extra.as_object().unwrap() {
            view[key] = value.clone();
        }
        view
    };
    let columns = json!({ "config": { "columns": { "type": "fixed", "count": 2 } } });
    for (view, reason) in [
        (without(words(), "text"), "missing field `text`"),
        (
            without(words(), "text_appearance"),
            "missing field `text_appearance`",
        ),
        (
            with(words(), "text", json!(null)),
            "invalid type: null, expected a string",
        ),
        (without(media(), "url"), "the image has no url"),
        (
            without(input(), "text_appearance"),
            "it has no text appearance",
        ),
        (item(json!({ "size": size() })), "an item has no view"),
        (item(json!({ "view": words() })), "an item has no size"),
        (around("container", json!({})), "an item has no view"),
        (around("pager", json!({})), "an item has no view"),
        (around("grid_layout", columns), "an item has no view"),
    ] {
        let layout = read(column(vec![words(), view]));
        let found = layout.unsupported_views();
        assert_eq!(found.len(), 1, "{reason}");
        assert_eq!(found[0].reason, reason);
        assert!(found[0].is_known, "{reason}");
    }
}

fn stops(view: Value) -> bool {
    !read(view).stopping_views().is_empty()
}

fn hidden(view: Value) -> Value {
    let never = json!({ "key": "never", "value": { "equals": "yes" } });
    let mut around = column(vec![view]);
    around["visibility"] = json!({ "default": false, "invert_when_state_matches": never });
    column(vec![words(), around])
}

/// The Web SDK builds only what is switched on. It asks the whole scene for pictures first.
#[test]
fn a_hidden_view_stops_the_scene_only_if_its_picture_is_missing() {
    let nothing = |kind: &str| json!({ "type": kind, "identifier": "it" });
    for harmless in [
        without(words(), "text"),
        without(words(), "text_appearance"),
        without(input(), "text_appearance"),
        nothing("label_button"),
        nothing("toggle"),
        nothing("scroll_layout"),
        nothing("button_layout"),
        nothing("dropdown_input"),
    ] {
        assert!(stops(column(vec![words(), harmless.clone()])), "{harmless}");
        assert!(!stops(hidden(harmless.clone())), "{harmless}");
    }
    let items = json!([{ "size": { "width": 10, "height": 10 } }]);
    for harmful in [
        without(media(), "url"),
        nothing("image_button"),
        json!({ "type": "container", "items": items }),
        json!({ "type": "pager", "items": items }),
        json!({ "type": "linear_layout", "direction": "vertical", "items": items }),
        json!({
            "type": "grid_layout", "items": items,
            "config": { "columns": { "type": "fixed", "count": 2 } },
        }),
    ] {
        assert!(stops(hidden(harmful.clone())), "{harmful}");
    }
    assert!(!stops(hidden(media())));
}

/// Its search for pictures goes through a view that it cannot build, too.
#[test]
fn a_missing_picture_stops_the_scene_inside_an_unreadable_view_as_well() {
    let button = json!({ "type": "image_button", "identifier": "it" });
    let size = json!({ "width": 10, "height": 10 });
    let container =
        |view: Value| json!({ "type": "container", "items": [{ "size": size, "view": view }] });
    let toggle = |view: Value| json!({ "type": "radio_input_toggle_layout", "view": view });
    let kinds: [&dyn Fn(Value) -> Value; 2] = [&container, &toggle];
    for unreadable in kinds {
        for harmless in [words(), media(), without(words(), "text")] {
            assert!(stops(unreadable(harmless.clone())), "{harmless}");
            assert!(!stops(hidden(unreadable(harmless.clone()))), "{harmless}");
        }
        for harmful in [button.clone(), without(media(), "url")] {
            for inside in [harmful.clone(), column(vec![words(), harmful.clone()])] {
                assert!(stops(hidden(unreadable(inside.clone()))), "{inside}");
            }
        }
    }
}

/// Null is no list of styles, and the Web SDK goes through that list.
#[test]
fn a_look_with_null_for_its_styles_stops_the_scene() {
    let dropdown = with(input(), "type", json!("dropdown_input"));
    let dropdown = with(dropdown, "options", json!([]));
    for view in [words(), input(), dropdown] {
        let styled = |styles: Value| {
            let look = with(view["text_appearance"].clone(), "styles", styles);
            with(view.clone(), "text_appearance", look)
        };
        assert!(!stops(styled(json!([]))), "{view}");
        assert!(stops(styled(json!(null))), "{view}");
        assert!(!stops(hidden(styled(json!(null)))), "{view}");
    }
}

/// The Web SDK looks only whether there is a view, and draws nothing for an odd one.
#[test]
fn a_grid_does_without_an_odd_header_or_footer() {
    for edge in ["header", "footer"] {
        let grid = |value: Value| {
            json!({
                "type": "grid_layout", "items": [], edge: value,
                "config": { "columns": { "type": "fixed", "count": 2 } },
            })
        };
        for odd in [json!(0), json!(5), json!(false), json!(""), json!("odd")] {
            let layout = read(column(vec![words(), grid(json!({ "view": odd }))]));
            assert!(layout.stopping_views().is_empty(), "{edge} {odd}");
        }
        for bad in [
            json!(null),
            json!(5),
            json!("odd"),
            json!({}),
            json!({ "view": null }),
        ] {
            assert!(stops(grid(bad.clone())), "{edge} {bad}");
        }
    }
}

/// The search for pictures leaves out the header and the footer of a grid.
#[test]
fn a_hidden_grid_may_have_an_edge_without_its_picture() {
    let button = json!({ "type": "image_button", "identifier": "it" });
    let item = |view: Value| json!({ "view": view, "size": { "width": 10, "height": 10 } });
    let grid = |key: &str, value: Value| {
        let empty = json!({
            "type": "grid_layout", "items": [],
            "config": { "columns": { "type": "fixed", "count": 2 } },
        });
        with(empty, key, value)
    };
    for edge in ["header", "footer"] {
        for inner in [button.clone(), column(vec![button.clone()])] {
            let grid = grid(edge, item(inner));
            assert!(stops(grid.clone()), "{grid}");
            assert!(!stops(hidden(grid.clone())), "{grid}");
        }
    }
    assert!(stops(hidden(grid("items", json!([item(button)])))));
}

/// The place of the image stays empty there, and all else is drawn.
#[test]
fn an_edge_of_a_grid_does_without_the_url_of_an_image() {
    let image = |url: Value| {
        let image = json!({ "type": "media", "media_type": "image", "media_fit": "center_inside" });
        with(image, "url", url)
    };
    let item = |view: Value| json!({ "view": view, "size": { "width": 10, "height": 10 } });
    for url in [json!(null), json!(5)] {
        for edge in ["header", "footer", "items"] {
            for inner in [
                image(url.clone()),
                column(vec![words(), image(url.clone())]),
            ] {
                let place = item(inner);
                let place = if edge == "items" {
                    json!([place])
                } else {
                    place
                };
                let mut grid = json!({
                    "type": "grid_layout", "items": [],
                    "config": { "columns": { "type": "fixed", "count": 2 } },
                });
                grid[edge] = place;
                let grid = column(vec![words(), grid]);
                assert_eq!(stops(grid.clone()), edge == "items", "{grid}");
                let scene =
                    SceneState::new(Arc::new(read(grid.clone())), Environment::default(), "");
                assert!(edge == "items" || !scene.is_broken(), "{grid}");
            }
        }
    }
}

/// Only the picture itself counts, and not what else is wrong with its view.
#[test]
fn a_hidden_button_stops_the_scene_only_without_an_image() {
    let button =
        |image: Value| json!({ "type": "image_button", "identifier": "it", "image": image });
    let icon = |color: Value| json!({ "type": "icon", "icon": "close", "color": color });
    let of = |url: Value| json!({ "type": "url", "url": url });
    for harmless in [
        icon(json!({ "default": { "hex": "odd" } })),
        icon(json!({ "default": { "hex": "#FF0000", "alpha": "odd" } })),
        icon(json!({})),
        icon(json!(5)),
        json!({}),
        json!([]),
        without(of(json!(null)), "url"),
        of(json!("https://pictures.example/it.png")),
    ] {
        assert!(!stops(hidden(button(harmless.clone()))), "{harmless}");
    }
    let bad = [json!(null), json!(5), json!(true)];
    let images = [json!("odd")].into_iter().chain(bad.clone());
    for harmful in images
        .chain(bad.map(of))
        .chain([of(json!({})), of(json!([]))])
    {
        assert!(stops(hidden(button(harmful.clone()))), "{harmful}");
    }
    assert!(stops(hidden(without(button(json!(null)), "image"))));
}

/// The Web SDK builds the page that shows and the next one.
#[test]
fn a_view_on_a_later_page_does_not_stop_the_scene() {
    let pages = |bad: usize| {
        let page = |index| match index == bad {
            true => without(words(), "text"),
            false => words(),
        };
        let items: Vec<_> = (0..4)
            .map(|index| json!({ "identifier": index.to_string(), "view": page(index) }))
            .collect();
        let pager = json!({ "type": "pager", "items": items });
        json!({ "type": "pager_controller", "identifier": "pages", "view": pager })
    };
    assert_eq!(
        [0, 1, 2, 3].map(|bad| stops(pages(bad))),
        [true, true, false, false]
    );
}

/// The Web SDK looks at a label once its overrides are applied.
#[test]
fn a_label_can_get_what_it_lacks_from_an_override() {
    let lacking = |key: &str, own: Option<Value>, overrides: Value| {
        let mut bare = without(words(), key);
        if let Some(own) = own {
            bare[key] = own;
        }
        with(bare, "view_overrides", json!({ key: overrides }))
    };
    let never = json!({ "key": "never", "value": { "equals": "yes" } });
    let look = words()["text_appearance"].clone();
    for (key, value) in [("text", json!("Given")), ("text_appearance", look)] {
        let given = json!({ "value": value });
        let not_now = json!({ "value": value, "when_state_matches": never });
        for own in [None, Some(json!(null))] {
            for enough in [json!([given]), json!([not_now, given])] {
                let view = lacking(key, own.clone(), enough);
                let around = button("go", json!({ "label": view }));
                assert!(!stops(column(vec![view.clone()])), "{view}");
                assert!(!stops(column(vec![around])), "{view}");
            }
            for too_little in [
                json!([]),
                json!(5),
                json!([5]),
                json!([not_now]),
                json!([{}, given]),
            ] {
                let view = lacking(key, own.clone(), too_little);
                let around = button("go", json!({ "label": view }));
                assert!(stops(column(vec![words(), view.clone()])), "{view}");
                assert!(stops(column(vec![words(), around])), "{view}");
                assert!(!stops(hidden(view.clone())), "{view}");
            }
        }
    }
}

#[test]
fn the_overrides_of_a_label_are_read_like_its_own_values() {
    let scene = |own: Value, key: &str, value: Value| {
        let mut view = with(
            words(),
            "view_overrides",
            json!({ key: [{ "value": value }] }),
        );
        view[key] = own;
        SceneState::new(
            Arc::new(read(column(vec![view]))),
            Environment::default(),
            "s",
        )
    };
    let label = |scene: &SceneState| {
        let mut content = None;
        scene.layout().view.walk(&mut |view| {
            if let ViewKind::Label(label) = &view.kind {
                let it = scene.label(view.id, label);
                content = Some((it.text.to_owned(), it.appearance.clone()));
            }
        });
        content.unwrap()
    };
    for own in [json!(null), json!("Own")] {
        for (value, text) in [(json!(["a", "b"]), "ab"), (json!([]), ""), (json!(""), "")] {
            let scene = scene(own.clone(), "text", value);
            assert!(!scene.is_broken());
            assert_eq!(label(&scene).0, text);
        }
    }
    let large = json!({ "font_size": 40 });
    for own in [json!(null), large] {
        for odd in [
            json!(""),
            json!(0),
            json!(false),
            json!(5),
            json!([]),
            json!({}),
        ] {
            let scene = scene(own.clone(), "text_appearance", odd.clone());
            assert!(!scene.is_broken(), "{odd}");
            assert_eq!(label(&scene).1, TextAppearance::default(), "{odd}");
        }
    }
    for odd in [json!(5), json!(false), json!({})] {
        assert!(scene(json!(null), "text", odd.clone()).is_broken(), "{odd}");
    }
}

/// What the Web SDK shows of a view with each of these, measured in 2.25.2.
#[test]
fn a_visibility_that_lacks_something_hides_or_shows_its_view() {
    let unset = json!({ "key": "never", "value": { "is_present": false } });
    let set = json!({ "key": "never", "value": { "is_present": true } });
    for (visibility, shows) in [
        (json!({}), false),
        (json!({ "default": false }), false),
        (json!({ "default": true }), true),
        (json!({ "invert_when_state_matches": set }), false),
        (json!({ "invert_when_state_matches": unset }), true),
        (
            json!({ "default": null, "invert_when_state_matches": set }),
            false,
        ),
        (
            json!({ "default": null, "invert_when_state_matches": unset }),
            true,
        ),
        (
            json!({ "default": false, "invert_when_state_matches": null }),
            false,
        ),
        (
            json!({ "default": 0, "invert_when_state_matches": set }),
            false,
        ),
        (
            json!({ "default": 1, "invert_when_state_matches": set }),
            true,
        ),
        (
            json!({ "default": "yes", "invert_when_state_matches": set }),
            true,
        ),
        (
            json!({ "default": "yes", "invert_when_state_matches": unset }),
            false,
        ),
        (
            json!({ "default": "false", "invert_when_state_matches": set }),
            true,
        ),
    ] {
        let layout = read(column(vec![
            words(),
            with(words(), "visibility", visibility.clone()),
        ]));
        let ViewKind::LinearLayout(rows) = &layout.view.kind else {
            panic!()
        };
        let view = rows.items[1].view.id;
        let scene = SceneState::new(Arc::new(layout), Environment::default(), "");
        assert_eq!(scene.is_visible(view), shows, "{visibility}");
    }
}

/// A window of 480 by 640 points in dark mode.
#[test]
fn the_window_decides_which_unreadable_views_stop_the_scene() {
    let window = Environment {
        dark_mode: true,
        window: Extent {
            width: 480.0,
            height: 640.0,
        },
        ..Environment::default()
    };
    let judged = |scope: Value, key: &str, value: Value| {
        let is_it = json!({ "scope": scope, "key": key, "value": { "equals": value } });
        let visibility = json!({ "default": true, "invert_when_state_matches": is_it });
        let broken = with(
            without(words(), "text_appearance"),
            "visibility",
            visibility,
        );
        let layout = read(column(vec![words(), broken]));
        !layout.stopping_views_in(&window, "").is_empty()
    };
    let of_window = json!(["$environment", "window"]);
    assert!(!judged(of_window.clone(), "orientation", json!("portrait")));
    assert!(judged(of_window.clone(), "orientation", json!("landscape")));
    assert!(!judged(of_window.clone(), "size", json!("small")));
    assert!(judged(of_window, "size", json!("medium")));
    assert!(!judged(json!(["$environment"]), "dark_mode", json!(true)));
    assert!(judged(json!(["$environment"]), "dark_mode", json!(false)));
}

fn shown_when(view: Value, key: &str) -> Value {
    let when = key_equals(key, json!(true));
    let visibility = json!({ "default": false, "invert_when_state_matches": when });
    with(view, "visibility", visibility)
}

/// What each of these taps showed was measured with pages one to five, on one of which an
/// unreadable view waits for "show".
#[test]
fn an_unreadable_view_stops_the_scene_on_every_page_that_is_built() {
    let tour = |bad: usize| {
        let pages = (0..5).map(|index| {
            let late = shown_when(without(words(), "text_appearance"), "show");
            let views = if index == bad {
                vec![words(), late]
            } else {
                vec![words()]
            };
            json!({ "identifier": format!("page {index}"), "view": column(views) })
        });
        let pages: Vec<_> = pages.collect();
        let pager = json!({ "type": "pager", "items": pages });
        let when = key_equals("away", json!(true));
        let visibility = json!({ "default": true, "invert_when_state_matches": when });
        let step = json!({ "type": "pager_step_navigation", "direction": "next" });
        let jump =
            |to: &str| json!({ "outcomes": [{ "type": "pager_jump_navigation", "page": to }] });
        with_state(column(vec![
            setter("show", "show", json!(true)),
            setter("take away", "away", json!(true)),
            setter("bring back", "away", json!(false)),
            json!({
                "type": "pager_controller", "identifier": "tour", "visibility": visibility,
                "view": column(vec![
                    pager,
                    button("next", json!({ "button_click": ["pager_next"] })),
                    button("back", json!({ "button_click": ["pager_previous"] })),
                    button("three on", json!({ "outcomes": [step, step, step] })),
                    button("start", jump("start")),
                    button("end", jump("end")),
                ]),
            }),
        ]))
    };
    for (taps, built) in [
        (&[][..], &[0, 1][..]),
        (&["next"], &[0, 1, 2]),
        (&["next", "next"], &[0, 1, 2, 3]),
        (&["next", "next", "back", "back"], &[0, 1, 2, 3]),
        (&["three on"], &[0, 1, 2, 3, 4]),
        // Not page three, which the jump passes.
        (&["end"], &[0, 1, 3, 4]),
        // A pager that was away starts to build anew around its page.
        (&["next", "next", "take away", "bring back"], &[1, 2, 3]),
        (&["end", "take away", "bring back", "start"], &[0, 1, 3, 4]),
    ] {
        let stops = (0..5).filter(|&bad| {
            let layout = Arc::new(read(tour(bad)));
            let mut scene = SceneState::new(layout, Environment::default(), "");
            scene.apply(SceneEvent::Displayed);
            for name in taps.iter().chain(&["show"]) {
                assert!(!scene.is_broken(), "{taps:?}, page {bad}, before {name}");
                let button = find(&scene.layout().view, name).unwrap();
                scene.apply(SceneEvent::Tapped(button));
            }
            scene.is_broken()
        });
        assert_eq!(stops.collect::<Vec<_>>(), built, "{taps:?}");
    }
}

/// From page one the way leads to page two, or to page three once "shortcut" is tapped.
#[test]
fn a_page_that_is_not_on_the_way_any_more_does_not_stop_the_scene() {
    let to = |page: &str| json!({ "page_id": page });
    let shortcut = json!({
        "page_id": "three", "when_state_matches": key_equals("shortcut", json!(true)),
    });
    let tour = |bad: usize| {
        let ways = [
            ("one", vec![shortcut.clone(), to("two")]),
            ("two", vec![to("three")]),
            ("three", vec![]),
        ];
        let pages = ways.into_iter().enumerate().map(|(index, (name, next))| {
            let late = shown_when(without(words(), "text_appearance"), "show");
            let views = if index == bad {
                vec![words(), late]
            } else {
                vec![words()]
            };
            json!({
                "identifier": name, "view": column(views),
                "branching": { "next_page": { "selectors": next } },
            })
        });
        let pages: Vec<_> = pages.collect();
        with_state(json!({
            "type": "pager_controller", "identifier": "tour",
            "branching": { "pager_completions": [] },
            "view": column(vec![
                json!({ "type": "pager", "items": pages }),
                setter("show", "show", json!(true)),
                setter("shortcut", "shortcut", json!(true)),
                button("next", json!({ "button_click": ["pager_next"] })),
                button("back", json!({ "button_click": ["pager_previous"] })),
            ]),
        }))
    };
    for (taps, built) in [
        (&[][..], &[0, 1][..]),
        (&["shortcut"], &[0, 2]),
        (&["next", "back"], &[0, 1, 2]),
        (&["next", "back", "shortcut"], &[0, 2]),
    ] {
        let stops = (0..3).filter(|&bad| {
            let layout = Arc::new(read(tour(bad)));
            let mut scene = SceneState::new(layout, Environment::default(), "");
            scene.apply(SceneEvent::Displayed);
            for name in taps.iter().chain(&["show"]) {
                let button = find(&scene.layout().view, name).unwrap();
                scene.apply(SceneEvent::Tapped(button));
            }
            scene.is_broken()
        });
        assert_eq!(stops.collect::<Vec<_>>(), built, "{taps:?}");
    }
}
