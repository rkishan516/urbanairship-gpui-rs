//! Scenes with views that lack something. What the Web SDK 2.25.2 does with each of them was
//! measured: it shows the view, leaves its place empty, or shows nothing of the scene.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::model::{
    AirshipLayout, BackgroundFill, ButtonContent, ButtonImage, MediaFit, TextInputType, View,
    ViewKind,
};
use serde_json::{Value, json};
use support::form::checkbox;
use support::stage::{black, button, column, label};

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
    ] {
        let layout = read(column(vec![words(), view]));
        let left_out = layout.unsupported_views();
        assert_eq!(left_out.len(), 1);
        assert_eq!(left_out[0].reason, reason);
        assert!(!left_out[0].is_known, "{reason}");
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
        (without(media(), "url"), "missing field `url`"),
        (
            without(input(), "text_appearance"),
            "missing field `text_appearance`",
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
