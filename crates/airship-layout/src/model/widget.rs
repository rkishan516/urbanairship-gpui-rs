//! Labels, media, images and buttons.

use std::sync::Arc;

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::graphic::{
    Background, ButtonImage, Icon, MediaFit, MediaType, Override, StackItem, UrlOverrides,
    UrlSelector, VideoOptions, stated_fit,
};
use super::outcome::Outcomes;
use super::pager::outcomes_without;
use super::style::{MarkdownOptions, Position, TextAppearance, length};
use super::view::{Unsupported, View};
use crate::lossy;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Label {
    pub text: String,
    /// Localisation key. `refs` are tried first, in order.
    #[serde(default, deserialize_with = "lossy::field")]
    pub r#ref: Option<String>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub refs: Vec<String>,
    #[serde(deserialize_with = "lossy::field")]
    pub text_appearance: TextAppearance,
    #[serde(default, deserialize_with = "lossy::field")]
    pub markdown: MarkdownOptions,
    #[serde(default, deserialize_with = "lossy::field")]
    pub accessibility_role: Option<LabelRole>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub icon_start: Option<FloatingIcon>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub icon_end: Option<FloatingIcon>,
    /// The view this label names or describes for assistive technology.
    #[serde(default, deserialize_with = "lossy::field")]
    pub labels: Option<LabelTarget>,
    /// Announce the label when it appears.
    #[serde(default, deserialize_with = "lossy::field")]
    pub is_accessibility_alert: bool,
    #[serde(default, rename = "view_overrides", deserialize_with = "lossy::field")]
    pub overrides: LabelOverrides,
    /// Set if the label itself lacks a part that an override can give it.
    #[serde(skip)]
    pub lacking: Option<Lacking>,
}

/// What a label shows only as long as an override gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lacking {
    pub text: bool,
    pub text_appearance: bool,
    /// What the label counts as while no override does.
    pub otherwise: Unsupported,
}

impl Label {
    pub(super) fn from_value(mut value: Value) -> serde_json::Result<Self> {
        if value["text"].is_array() {
            value["text"] = words(value["text"].take());
        }
        let text = !value["text"].is_string();
        let text_appearance = value["text_appearance"].is_null();
        if !text && !text_appearance {
            return serde_json::from_value(value);
        }
        if text_appearance && let Some(label) = value.as_object_mut() {
            label.shift_remove("text_appearance");
        }
        let error = match serde_json::from_value::<Self>(value.clone()) {
            Ok(label) => return Ok(label),
            Err(error) => error,
        };
        if text {
            value["text"] = "".into();
        }
        if text_appearance {
            value["text_appearance"] = Value::Object(Map::new());
        }
        let mut label: Self = serde_json::from_value(value)?;
        let overrides = &label.overrides;
        if (text && overrides.text.iter().all(|it| it.value.is_none()))
            || (text_appearance
                && overrides
                    .text_appearance
                    .iter()
                    .all(|it| it.value.is_none()))
        {
            return Err(error);
        }
        label.lacking = Some(Lacking {
            text,
            text_appearance,
            otherwise: Unsupported {
                view_type: "label".into(),
                reason: error.to_string(),
                is_known: true,
                stops_unseen: false,
                stops_hidden: false,
            },
        });
        Ok(label)
    }
}

/// The words of a label can be a list of texts.
fn words(value: Value) -> Value {
    let Value::Array(parts) = value else {
        return value;
    };
    let text: String = parts.iter().filter_map(Value::as_str).collect();
    text.into()
}

/// What is neither null nor an object says nothing about the look.
fn look(value: Value) -> Value {
    if value.is_null() || value.is_object() {
        value
    } else {
        Value::Object(Map::new())
    }
}

fn overriding_words<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Override<String>>, D::Error> {
    overriding(d, words)
}

fn overriding_look<'de, D>(d: D) -> Result<Vec<Override<TextAppearance>>, D::Error>
where
    D: Deserializer<'de>,
{
    overriding(d, look)
}

/// Overrides whose values are read with `read`, as the label reads its own.
fn overriding<'de, D, T>(d: D, read: fn(Value) -> Value) -> Result<Vec<Override<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let mut overrides = Value::deserialize(d)?;
    for it in overrides.as_array_mut().into_iter().flatten() {
        if let Some(value) = it.get_mut("value") {
            *value = read(value.take());
        }
    }
    lossy::list(overrides).map_err(D::Error::custom)
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct LabelOverrides {
    #[serde(deserialize_with = "overriding_words")]
    pub text: Vec<Override<String>>,
    #[serde(deserialize_with = "lossy::list")]
    pub r#ref: Vec<Override<String>>,
    #[serde(deserialize_with = "lossy::list")]
    pub refs: Vec<Override<Vec<String>>>,
    #[serde(deserialize_with = "overriding_look")]
    pub text_appearance: Vec<Override<TextAppearance>>,
    #[serde(deserialize_with = "lossy::list")]
    pub icon_start: Vec<Override<FloatingIcon>>,
    #[serde(deserialize_with = "lossy::list")]
    pub icon_end: Vec<Override<FloatingIcon>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LabelRole {
    /// Two if the layout names no level, as browsers read it out.
    Heading {
        #[serde(default = "second_level")]
        level: u8,
    },
}

fn second_level() -> u8 {
    2
}

/// An icon at the edge of a text, which stays put while the text wraps.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FloatingIcon {
    pub icon: Icon,
    /// Points between the icon and the text.
    #[serde(default, deserialize_with = "length")]
    pub space: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LabelTarget {
    pub view_id: String,
    #[serde(rename = "type")]
    pub relation: LabelRelation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelRelation {
    Labels,
    Describes,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Media {
    /// Names the video for the video controller above it.
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: Option<String>,
    pub url: String,
    #[serde(default, deserialize_with = "lossy::list")]
    pub url_selectors: Vec<UrlSelector>,
    pub media_type: MediaType,
    #[serde(default, deserialize_with = "stated_fit")]
    pub media_fit: MediaFit,
    #[serde(default, deserialize_with = "lossy::field")]
    pub position: Option<Position>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub video: Option<VideoOptions>,
    #[serde(default, rename = "view_overrides", deserialize_with = "lossy::field")]
    pub overrides: UrlOverrides,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct IconView {
    pub icon: Icon,
    #[serde(default, rename = "view_overrides", deserialize_with = "lossy::field")]
    pub overrides: IconOverrides,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct IconOverrides {
    #[serde(deserialize_with = "lossy::list")]
    pub icon: Vec<Override<Icon>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StackImageView {
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: Option<String>,
    #[serde(deserialize_with = "lossy::list")]
    pub items: Vec<StackItem>,
    #[serde(default, rename = "view_overrides", deserialize_with = "lossy::field")]
    pub overrides: StackOverrides,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct StackOverrides {
    #[serde(deserialize_with = "lossy::list")]
    pub items: Vec<Override<Vec<StackItem>>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Button {
    /// Empty if the layout has none.
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: String,
    #[serde(flatten, deserialize_with = "tap_outcomes")]
    pub outcomes: Outcomes,
    /// Copied into the tap report.
    #[serde(default)]
    pub reporting_metadata: Option<Value>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub tap_effect: TapEffect,
    #[serde(flatten)]
    pub content: ButtonContent,
}

/// The Web SDK reads the state actions of a button only in its `event_handlers`.
fn tap_outcomes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Outcomes, D::Error> {
    outcomes_without(&["state_actions"], deserializer)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type")]
pub enum ButtonContent {
    /// `label` is a label as a rule, but can be any view.
    #[serde(rename = "label_button")]
    Label {
        #[serde(deserialize_with = "label_view")]
        label: Arc<View>,
    },
    #[serde(rename = "image_button")]
    Image {
        image: ButtonImage,
        #[serde(default, rename = "view_overrides", deserialize_with = "lossy::field")]
        overrides: ImageOverrides,
    },
    #[serde(rename = "stack_image_button")]
    Stack {
        #[serde(deserialize_with = "lossy::list")]
        items: Vec<StackItem>,
        #[serde(default, rename = "view_overrides", deserialize_with = "lossy::field")]
        overrides: StackOverrides,
    },
    #[serde(rename = "button_layout")]
    Layout {
        view: Arc<View>,
        #[serde(default, deserialize_with = "lossy::field")]
        accessibility_role: Option<ButtonLayoutRole>,
        #[serde(default, deserialize_with = "lossy::list")]
        backgrounds: Vec<Background>,
    },
}

/// A label that says what it is, or a text without a type. The Web SDK draws an empty button for
/// anything else but null.
fn label_view<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Arc<View>, D::Error> {
    let mut object = match Value::deserialize(deserializer)? {
        Value::Null => return Err(D::Error::custom("the button has no label")),
        Value::Object(object) => object,
        _ => Map::new(),
    };
    if !object.get("type").is_some_and(Value::is_string) && object.contains_key("text") {
        object.insert("type".into(), "label".into());
    }
    Ok(Arc::new(View::from_object(object)))
}

impl ButtonContent {
    pub fn view(&self) -> Option<&Arc<View>> {
        match self {
            Self::Label { label: view } | Self::Layout { view, .. } => Some(view),
            Self::Image { .. } | Self::Stack { .. } => None,
        }
    }

    pub(super) fn view_mut(&mut self) -> Option<&mut Arc<View>> {
        match self {
            Self::Label { label: view } | Self::Layout { view, .. } => Some(view),
            Self::Image { .. } | Self::Stack { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ImageOverrides {
    #[serde(deserialize_with = "lossy::list")]
    pub image: Vec<Override<ButtonImage>>,
}

/// How assistive technology sees a button around a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ButtonLayoutRole {
    /// One button. The content is read as its name.
    Button,
    /// The views inside are read one by one.
    Container,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TapEffect {
    #[default]
    Default,
    None,
}
