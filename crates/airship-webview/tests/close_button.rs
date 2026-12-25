//! The close button that an older HTML message has above its page.

use std::sync::Arc;

use airship_gpui::layout::environment::Environment;
use airship_gpui::layout::legacy::DisplayContent;
use airship_gpui::layout::model::{AirshipLayout, Rgba};
use airship_gpui::layout::scene::SceneState;
use airship_webview::{CloseButton, close_button};
use serde_json::{Value, json};

const HTML_MESSAGE: &str =
    include_str!("../../airship-layout/tests/fixtures/messages/html-sized-airship.json");

fn message(text: &str) -> SceneState {
    let message: Value = serde_json::from_str(text).expect("a message");
    let kind = message["display_type"].as_str().expect("a display type");
    let layout = DisplayContent::parse(kind, message["display"].clone())
        .expect("a display")
        .into_layout()
        .expect("a layout");
    SceneState::new(Arc::new(layout), Environment::default(), "seed")
}

/// A scene with the shape of an HTML message: a page, and a close icon above
/// its corner.
fn scene() -> SceneState {
    let layout = json!({
        "version": 1,
        "presentation": {
            "type": "modal",
            "default_placement": { "size": { "width": "100%", "height": "100%" } },
        },
        "view": {
            "type": "container",
            "items": [
                {
                    "position": { "horizontal": "center", "vertical": "center" },
                    "size": { "width": "100%", "height": "100%" },
                    "view": { "type": "web_view", "url": "https://example.com" },
                },
                {
                    "position": { "horizontal": "end", "vertical": "top" },
                    "size": { "width": 48, "height": 48 },
                    "view": {
                        "type": "icon_view",
                        "icon": {
                            "type": "icon",
                            "icon": "close",
                            "color": { "default": { "type": "hex", "hex": "#000000", "alpha": 1 } },
                        },
                    },
                },
            ],
        },
    });
    let layout = AirshipLayout::from_value(layout).expect("a layout");
    SceneState::new(Arc::new(layout), Environment::default(), "seed")
}

#[test]
fn an_html_message_has_a_close_button_in_its_own_colour_on_a_plate() {
    let green = Rgba {
        red: 0,
        green: 255,
        blue: 0,
        alpha: 1.,
    };

    assert_eq!(
        close_button(&message(HTML_MESSAGE), "https://airship.com"),
        Some(CloseButton {
            icon: green,
            plate: Some(Rgba::BLACK.with_opacity(0.7)),
        }),
    );
}

#[test]
fn another_page_than_the_one_of_the_message_has_no_close_button() {
    assert_eq!(
        close_button(&message(HTML_MESSAGE), "https://example.com"),
        None
    );
}

#[test]
fn a_scene_that_is_not_an_older_message_keeps_its_own_buttons() {
    assert_eq!(close_button(&scene(), "https://example.com"), None);
}
