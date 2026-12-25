//! The messages of the example, written the way the server sends them.

use airship_gpui::layout::{legacy::DisplayContent, model::AirshipLayout};
use serde_json::{Value, json};

/// The samples that have a button in the window.
pub(crate) const NAMES: [&str; 8] = [
    "html",
    "html-full",
    "html-tall",
    "html-wide",
    "web",
    "youtube",
    "video",
    "bridge",
];

/// A message that the tests of the layout crate read too.
macro_rules! fixture {
    ($name:literal) => {
        fixture(include_str!(concat!(
            "../../../airship-layout/tests/fixtures/messages/",
            $name,
            ".json"
        )))
    };
}

/// The scene of the sample `name`. `local` is the address of the example's own server.
pub(crate) fn layout(name: &str, local: &str) -> Option<AirshipLayout> {
    let (kind, display) = match name {
        "html" => fixture!("html-sized-airship")?,
        "html-full" => fixture!("html-fullscreen-airship")?,
        "html-tall" => fixture!("html-sized-too-tall-airship")?,
        "html-wide" => fixture!("html-sized-too-wide-airship")?,
        "youtube" => fixture!("modal-youtube-video-modal")?,
        "web" => ("layout".to_owned(), web()),
        "video" => ("layout".to_owned(), video(local)),
        _ => ("html".to_owned(), bridge(name, local)?),
    };
    DisplayContent::parse(&kind, display).ok()?.into_layout()
}

fn fixture(message: &str) -> Option<(String, Value)> {
    let mut message: Value = serde_json::from_str(message).ok()?;
    let kind = message["display_type"].as_str()?.to_owned();
    Some((kind, message["display"].take()))
}

/// An HTML message with a page of the example's own server, which calls the bridge.
///
/// With a name such as `bridge-close` the page takes that step by itself.
fn bridge(name: &str, local: &str) -> Option<Value> {
    let step = match name {
        "bridge" => "",
        _ => name.strip_prefix("bridge-")?,
    };
    Some(json!({
        "url": format!("{local}/bridge?then={step}"),
        "width": 380, "height": 460, "border_radius": 10,
        "background_color": "#ffffffff", "dismiss_button_color": "#ff0f172a",
    }))
}

/// A scene with a page between a title and a button of its own.
fn web() -> Value {
    let page = json!({ "type": "web_view", "url": "https://example.com" });
    modal(list(vec![
        item(json!("auto"), title("A page inside a scene")),
        item(json!(300), page),
        item(json!(46), button("done", "Done", "dismiss")),
    ]))
}

/// A scene with a video file and buttons that steer it.
fn video(local: &str) -> Value {
    let clip = json!({
        "type": "media", "identifier": "clip", "media_type": "video",
        "media_fit": "center_inside", "url": format!("{local}/video"),
        "content_description": "A clip of the example",
        "video": {
            "aspect_ratio": 1.7777777777777777, "show_controls": true, "autoplay": true,
            "muted": true, "loop": true,
        },
    });
    let view = list(vec![
        item(json!("auto"), title("A video inside a scene")),
        item(json!("auto"), clip),
        item(
            json!(46),
            button("play", "Play or pause", "video_toggle_play"),
        ),
        item(
            json!(46),
            button("sound", "Sound on or off", "video_toggle_mute"),
        ),
        item(json!(46), button("done", "Done", "dismiss")),
    ]);
    modal(json!({ "type": "video_controller", "identifier": "videos", "view": view }))
}

fn color(hex: &str, alpha: f64) -> Value {
    json!({ "default": { "type": "hex", "hex": hex, "alpha": alpha } })
}

fn modal(view: Value) -> Value {
    let presentation = json!({
        "type": "modal", "dismiss_on_touch_outside": true,
        "default_placement": {
            "size": { "width": 440, "height": "auto", "max_width": "92%", "max_height": "92%" },
            "shade_color": color("#000000", 0.5), "background_color": color("#FFFFFF", 1.),
            "border": { "radius": 16 },
        },
    });
    json!({ "layout": { "version": 1, "presentation": presentation, "view": view } })
}

fn list(items: Vec<Value>) -> Value {
    json!({ "type": "linear_layout", "direction": "vertical", "items": items })
}

fn item(height: Value, view: Value) -> Value {
    json!({
        "size": { "width": "100%", "height": height }, "view": view,
        "margin": { "top": 6, "bottom": 6, "start": 16, "end": 16 },
    })
}

fn title(words: &str) -> Value {
    json!({
        "type": "label", "text": words, "text_appearance": {
            "font_size": 18, "color": color("#0F172A", 1.), "alignment": "start",
            "styles": ["bold"],
        },
    })
}

fn button(identifier: &str, words: &str, click: &str) -> Value {
    let words = json!({
        "type": "label", "text": words, "text_appearance": {
            "font_size": 15, "color": color("#FFFFFF", 1.), "alignment": "center",
            "styles": ["bold"],
        },
    });
    json!({
        "type": "label_button", "identifier": identifier, "label": words,
        "button_click": [click], "background_color": color("#1D4ED8", 1.),
        "border": { "radius": 10 },
    })
}
