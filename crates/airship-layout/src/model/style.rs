//! Sizes, positions, borders, shadows, text styles and markdown options.

use std::fmt;

use serde::de::{DeserializeOwned, Visitor};
use serde::{Deserialize, Deserializer};

use super::color::{LayoutColor, or_rgb, or_unseen};
use crate::environment::{Environment, Platform};
use crate::lossy;

/// A width or height. A text is read as CSS reads it, where a length needs a unit. What CSS
/// refuses is `Auto`, as in the Web SDK.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Dimension {
    Points(f64),
    /// Percent of the parent, 0 to 100.
    Percent(f64),
    /// As large as the content needs.
    #[default]
    Auto,
}

impl<'de> Deserialize<'de> for Dimension {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DimensionVisitor;
        impl Visitor<'_> for DimensionVisitor {
            type Value = Dimension;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a number, a percentage or \"auto\"")
            }

            fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Dimension, E> {
                Ok(if value < 0.0 {
                    Dimension::Auto
                } else {
                    Dimension::Points(value.limited())
                })
            }

            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Dimension, E> {
                self.visit_f64(value as f64)
            }

            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Dimension, E> {
                self.visit_f64(value as f64)
            }

            fn visit_str<E>(self, value: &str) -> Result<Dimension, E> {
                let value = length_trim(value);
                let length = if let Some(percent) = value.strip_suffix('%') {
                    css_number(percent).map(|it| Dimension::Percent(it.limited()))
                } else {
                    css_length(value).map(|it| Dimension::Points(it.limited()))
                };
                Ok(length.unwrap_or(Dimension::Auto))
            }
        }
        deserializer.deserialize_any(DimensionVisitor)
    }
}

const CSS_SPACES: [char; 5] = [' ', '\t', '\n', '\r', '\u{c}'];

/// Takes off what CSS counts as space, which is less than Unicode does.
pub(super) fn css_trim(text: &str) -> &str {
    text.trim_matches(CSS_SPACES)
}

/// After a length the Web SDK forgives what JavaScript counts as space, before it only what CSS does.
fn length_trim(text: &str) -> &str {
    let is_space = |it: char| it == '\u{feff}' || (it.is_whitespace() && it != '\u{85}');
    text.trim_start_matches(CSS_SPACES)
        .trim_end_matches(is_space)
}

/// The points of a length with an absolute unit. Only 0 can do without one.
fn css_length(text: &str) -> Option<f64> {
    const UNITS: [(&str, f64); 7] = [
        ("px", 1.0),
        ("in", 96.0),
        ("cm", 96.0 / 2.54),
        ("mm", 96.0 / 25.4),
        ("pt", 96.0 / 72.0),
        ("pc", 16.0),
        ("q", 96.0 / 101.6),
    ];
    let lower = text.to_ascii_lowercase();
    let with_unit = UNITS
        .iter()
        .find_map(|(unit, points)| Some((lower.strip_suffix(unit)?, points)));
    match with_unit {
        Some((number, points)) => Some(css_number(number)? * points),
        None => css_number(text).filter(|it| *it == 0.0),
    }
}

/// The number in front of a unit, if a length can have it.
fn css_number(text: &str) -> Option<f64> {
    if !text.ends_with(|last: char| last.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|it| *it >= 0.0)
}

pub(super) trait Length: DeserializeOwned + Default {
    /// Edge has no length beyond this one, and draws a longer one like it.
    const LONGEST: f64 = 33_554_428.0;

    fn limited(self) -> Self;
}

impl Length for f64 {
    fn limited(self) -> Self {
        self.clamp(-Self::LONGEST, Self::LONGEST)
    }
}

impl Length for Option<f64> {
    fn limited(self) -> Self {
        self.map(Length::limited)
    }
}

/// Like [`lossy::field`] for a number of points.
pub(super) fn length<'de, D: Deserializer<'de>, T: Length>(d: D) -> Result<T, D::Error> {
    lossy::field(d).map(T::limited)
}

/// Like [`length`], for a length without which its object cannot be read.
pub(super) fn strict_length<'de, D: Deserializer<'de>, T: Length>(d: D) -> Result<T, D::Error> {
    T::deserialize(d).map(T::limited)
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Size {
    pub width: Dimension,
    pub height: Dimension,
    /// Width divided by height.
    #[serde(default, deserialize_with = "lossy::field")]
    pub aspect_ratio: Option<f64>,
}

impl Size {
    pub const FULL_WIDTH: Self = Self {
        width: Dimension::Percent(100.0),
        height: Dimension::Auto,
        aspect_ratio: None,
    };
}

/// The size of a presentation, with limits. What cannot be read is as large as the content needs.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
pub struct ConstrainedSize {
    #[serde(default, deserialize_with = "lossy::field")]
    pub width: Dimension,
    #[serde(default, deserialize_with = "lossy::field")]
    pub height: Dimension,
    #[serde(default, deserialize_with = "lossy::field")]
    pub min_width: Option<Dimension>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub max_width: Option<Dimension>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub min_height: Option<Dimension>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub max_height: Option<Dimension>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub aspect_ratio: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Margin {
    #[serde(deserialize_with = "length")]
    pub top: f64,
    #[serde(deserialize_with = "length")]
    pub bottom: f64,
    #[serde(deserialize_with = "length")]
    pub start: f64,
    #[serde(deserialize_with = "length")]
    pub end: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HorizontalPosition {
    Start,
    #[default]
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerticalPosition {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Position {
    #[serde(deserialize_with = "lossy::field")]
    pub horizontal: HorizontalPosition,
    #[serde(deserialize_with = "lossy::field")]
    pub vertical: VerticalPosition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Border {
    #[serde(deserialize_with = "length")]
    pub radius: Option<f64>,
    /// Wins over `radius`.
    #[serde(deserialize_with = "lossy::field")]
    pub corner_radius: Option<CornerRadius>,
    #[serde(deserialize_with = "length")]
    pub stroke_width: Option<f64>,
    #[serde(deserialize_with = "or_rgb::<_, 0>")]
    pub stroke_color: Option<LayoutColor>,
}

impl Border {
    pub fn corners(&self) -> CornerRadius {
        let all = self.radius.unwrap_or(0.0);
        self.corner_radius.unwrap_or(CornerRadius {
            top_left: all,
            top_right: all,
            bottom_left: all,
            bottom_right: all,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct CornerRadius {
    #[serde(deserialize_with = "length")]
    pub top_left: f64,
    #[serde(deserialize_with = "length")]
    pub top_right: f64,
    #[serde(deserialize_with = "length")]
    pub bottom_left: f64,
    #[serde(deserialize_with = "length")]
    pub bottom_right: f64,
}

/// Shadows, one per platform.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct Shadow {
    #[serde(default, deserialize_with = "lossy::list")]
    pub selectors: Vec<ShadowSelector>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ShadowSelector {
    pub platform: Option<Platform>,
    pub shadow: ShadowStyles,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ShadowStyles {
    pub box_shadow: Option<BoxShadow>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BoxShadow {
    #[serde(deserialize_with = "or_unseen")]
    pub color: LayoutColor,
    /// Spread.
    #[serde(default, deserialize_with = "length")]
    pub radius: f64,
    #[serde(default, deserialize_with = "length")]
    pub blur_radius: f64,
    #[serde(default, deserialize_with = "length")]
    pub offset_x: f64,
    #[serde(default, deserialize_with = "length")]
    pub offset_y: f64,
}

impl Shadow {
    pub fn resolve(&self, environment: &Environment) -> Option<&BoxShadow> {
        self.selectors
            .iter()
            .find(|it| it.platform.is_none_or(|it| it == environment.platform))?
            .shadow
            .box_shadow
            .as_ref()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignment {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextStyle {
    Bold,
    Italic,
    #[serde(alias = "underline")]
    Underlined,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct TextAppearance {
    #[serde(deserialize_with = "or_rgb::<_, 0>")]
    pub color: Option<LayoutColor>,
    #[serde(deserialize_with = "lossy::field")]
    pub font_size: Option<f64>,
    #[serde(deserialize_with = "lossy::field")]
    pub alignment: Option<TextAlignment>,
    #[serde(deserialize_with = "lossy::list")]
    pub styles: Vec<TextStyle>,
    /// In order of preference.
    #[serde(deserialize_with = "lossy::list")]
    pub font_families: Vec<String>,
    /// 100 to 900. Wins over the bold style.
    #[serde(deserialize_with = "lossy::field")]
    pub font_weight: Option<f64>,
    #[serde(deserialize_with = "lossy::field")]
    pub line_height_multiplier: Option<f64>,
    #[serde(deserialize_with = "lossy::field")]
    pub kerning: Option<f64>,
    #[serde(deserialize_with = "or_rgb::<_, 0x757575>")]
    pub place_holder_color: Option<LayoutColor>,
}

impl TextAppearance {
    pub const DEFAULT_FONT_SIZE: f64 = 16.0;

    pub fn size(&self) -> f64 {
        self.font_size.unwrap_or(Self::DEFAULT_FONT_SIZE)
    }

    pub fn has(&self, style: TextStyle) -> bool {
        self.styles.contains(&style)
    }
}

/// How a label treats markdown. Markdown is on unless it is disabled.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct MarkdownOptions {
    #[serde(deserialize_with = "lossy::field")]
    pub disabled: bool,
    #[serde(deserialize_with = "lossy::field")]
    pub appearance: MarkdownAppearance,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct MarkdownAppearance {
    #[serde(deserialize_with = "lossy::field")]
    pub anchor: Option<AnchorAppearance>,
    #[serde(deserialize_with = "lossy::field")]
    pub highlight: Option<HighlightAppearance>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct AnchorAppearance {
    #[serde(deserialize_with = "or_rgb::<_, 0x0000EE>")]
    pub color: Option<LayoutColor>,
    #[serde(deserialize_with = "lossy::list")]
    pub styles: Vec<TextStyle>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct HighlightAppearance {
    #[serde(deserialize_with = "or_rgb::<_, 0xFFFF00>")]
    pub color: Option<LayoutColor>,
    #[serde(deserialize_with = "length")]
    pub corner_radius: Option<f64>,
}
