//! What the messages contain.

use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};
use thiserror::Error;

use crate::lossy;
use crate::model::{ActionsPayload, AirshipLayout, LayoutError, MediaType, Rgba, TextStyle};

/// The `display` of an in-app message.
#[derive(Debug, Clone, PartialEq)]
pub enum DisplayContent {
    Layout(AirshipLayout),
    Banner(Banner),
    Modal(Modal),
    Fullscreen(Fullscreen),
    Html(Html),
    /// For the app to draw.
    Custom(Value),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DisplayError {
    #[error("unknown display type {0:?}")]
    UnknownType(String),
    #[error("display does not decode: {0}")]
    Malformed(String),
    #[error("the message has neither a heading nor a body")]
    NoText,
    #[error("a banner has room for {max} buttons, not {0}", max = Banner::MAX_BUTTONS)]
    TooManyButtons(usize),
    #[error("the message has no address to load")]
    NoUrl,
    #[error(transparent)]
    Layout(#[from] LayoutError),
}

impl DisplayContent {
    /// Reads the `display_type` and `display` of a message, and rejects one
    /// that has nothing to show.
    pub fn parse(display_type: &str, mut display: Value) -> Result<Self, DisplayError> {
        Ok(match display_type {
            "layout" => {
                let layout = display.get_mut("layout").map(Value::take);
                Self::Layout(AirshipLayout::from_value(layout.unwrap_or_default())?)
            }
            "banner" => {
                let banner: Banner = decode(display)?;
                require_text(banner.heading.as_ref(), banner.body.as_ref())?;
                if banner.buttons.len() > Banner::MAX_BUTTONS {
                    return Err(DisplayError::TooManyButtons(banner.buttons.len()));
                }
                Self::Banner(banner)
            }
            "modal" => {
                let modal: Modal = decode(display)?;
                require_text(modal.card.heading.as_ref(), modal.card.body.as_ref())?;
                Self::Modal(modal)
            }
            "fullscreen" => {
                let fullscreen: Fullscreen = decode(display)?;
                let card = &fullscreen.card;
                require_text(card.heading.as_ref(), card.body.as_ref())?;
                Self::Fullscreen(fullscreen)
            }
            "html" => {
                let html: Html = decode(display)?;
                if html.url.is_empty() {
                    return Err(DisplayError::NoUrl);
                }
                Self::Html(html)
            }
            "custom" => Self::Custom(display),
            other => return Err(DisplayError::UnknownType(other.to_owned())),
        })
    }
}

fn decode<T: for<'de> Deserialize<'de>>(display: Value) -> Result<T, DisplayError> {
    serde_json::from_value(display).map_err(|error| DisplayError::Malformed(error.to_string()))
}

fn require_text(heading: Option<&TextInfo>, body: Option<&TextInfo>) -> Result<(), DisplayError> {
    match heading.or(body) {
        Some(_) => Ok(()),
        None => Err(DisplayError::NoText),
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Banner {
    #[serde(default, deserialize_with = "lossy::field")]
    pub heading: Option<TextInfo>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub body: Option<TextInfo>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub media: Option<MediaInfo>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub buttons: Vec<ButtonInfo>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub button_layout: ButtonLayout,
    #[serde(default, deserialize_with = "lossy::field")]
    pub template: BannerTemplate,
    #[serde(default, deserialize_with = "lossy::field")]
    pub placement: BannerEdge,
    /// Seconds.
    #[serde(default, deserialize_with = "lossy::field")]
    pub duration: Option<f64>,
    #[serde(default, deserialize_with = "hex_color")]
    pub background_color: Option<Rgba>,
    #[serde(default, deserialize_with = "hex_color")]
    pub dismiss_button_color: Option<Rgba>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub border_radius: f64,
    /// Run by a click on the banner itself.
    #[serde(default, deserialize_with = "lossy::field")]
    pub actions: ActionsPayload,
}

impl Banner {
    pub const MAX_BUTTONS: usize = 2;
    pub const DEFAULT_DURATION: f64 = 15.0;
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Modal {
    #[serde(flatten)]
    pub card: Card,
    #[serde(default, deserialize_with = "lossy::field")]
    pub border_radius: f64,
    /// Fill a small window.
    #[serde(default, deserialize_with = "lossy::field")]
    pub allow_fullscreen_display: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Fullscreen {
    #[serde(flatten)]
    pub card: Card,
}

/// What modal and fullscreen messages have in common.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Card {
    #[serde(default, deserialize_with = "lossy::field")]
    pub heading: Option<TextInfo>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub body: Option<TextInfo>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub media: Option<MediaInfo>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub footer: Option<ButtonInfo>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub buttons: Vec<ButtonInfo>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub button_layout: ButtonLayout,
    #[serde(default, deserialize_with = "lossy::field")]
    pub template: CardTemplate,
    #[serde(default, deserialize_with = "hex_color")]
    pub background_color: Option<Rgba>,
    #[serde(default, deserialize_with = "hex_color")]
    pub dismiss_button_color: Option<Rgba>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Html {
    #[serde(default)]
    pub url: String,
    #[serde(default, deserialize_with = "lossy::field")]
    pub width: Option<f64>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub height: Option<f64>,
    /// Keep the shape of `width` by `height` in a smaller window.
    #[serde(default, deserialize_with = "lossy::field")]
    pub aspect_lock: bool,
    /// Wait for a connection before the message shows.
    #[serde(default, deserialize_with = "lossy::field")]
    pub require_connectivity: bool,
    #[serde(default, deserialize_with = "hex_color")]
    pub background_color: Option<Rgba>,
    #[serde(default, deserialize_with = "hex_color")]
    pub dismiss_button_color: Option<Rgba>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub border_radius: f64,
    /// Fill a small window.
    #[serde(default, deserialize_with = "lossy::field")]
    pub allow_fullscreen_display: bool,
    /// Fill every window.
    #[serde(default, deserialize_with = "lossy::field")]
    pub force_fullscreen_display: bool,
}

/// A text that is not empty.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TextInfo {
    #[serde(deserialize_with = "not_empty")]
    pub text: String,
    #[serde(default, deserialize_with = "hex_color")]
    pub color: Option<Rgba>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub size: Option<f64>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub alignment: Option<Alignment>,
    #[serde(default, rename = "style", deserialize_with = "lossy::list")]
    pub styles: Vec<TextStyle>,
    /// In order of preference.
    #[serde(default, rename = "font_family", deserialize_with = "lossy::list")]
    pub font_families: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MediaInfo {
    pub url: String,
    #[serde(rename = "type")]
    pub media_type: MediaType,
    /// Read by assistive technology.
    #[serde(default, deserialize_with = "lossy::field")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ButtonInfo {
    /// 1 to 100 characters.
    #[serde(rename = "id", deserialize_with = "identifier")]
    pub identifier: String,
    pub label: TextInfo,
    #[serde(default, deserialize_with = "lossy::field")]
    pub behavior: ButtonBehavior,
    #[serde(default, deserialize_with = "lossy::field")]
    pub actions: Map<String, Value>,
    #[serde(default, deserialize_with = "hex_color")]
    pub background_color: Option<Rgba>,
    #[serde(default, deserialize_with = "hex_color")]
    pub border_color: Option<Rgba>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub border_radius: f64,
}

/// Either way the message closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonBehavior {
    #[default]
    Dismiss,
    /// The message never shows again.
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonLayout {
    /// Below each other.
    #[default]
    Stacked,
    /// Side by side, touching.
    Joined,
    /// Side by side, with space between them.
    Separate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BannerTemplate {
    #[default]
    MediaLeft,
    MediaRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BannerEdge {
    Top,
    #[default]
    Bottom,
}

/// The order from top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardTemplate {
    HeaderMediaBody,
    #[default]
    MediaHeaderBody,
    HeaderBodyMedia,
}

fn hex_color<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Rgba>, D::Error> {
    let text: String = lossy::field(deserializer)?;
    Ok(Rgba::from_hex(&text))
}

fn not_empty<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    if text.is_empty() {
        return Err(serde::de::Error::custom("an empty text"));
    }
    Ok(text)
}

fn identifier<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = not_empty(deserializer)?;
    if text.chars().count() > 100 {
        return Err(serde::de::Error::custom("a button id over 100 characters"));
    }
    Ok(text)
}
