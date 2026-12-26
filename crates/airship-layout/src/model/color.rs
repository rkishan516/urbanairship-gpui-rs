//! Colours and the selectors that pick one for an environment.

use std::fmt;

use indexmap::IndexMap;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::environment::{Condition, Environment};
use crate::lossy;

#[derive(Clone, Copy, PartialEq)]
pub struct Rgba {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    /// 0.0 to 1.0.
    pub alpha: f32,
}

impl Rgba {
    pub const BLACK: Self = Self::opaque(0, 0, 0);
    pub const WHITE: Self = Self::opaque(255, 255, 255);
    pub const TRANSPARENT: Self = Self {
        red: 0,
        green: 0,
        blue: 0,
        alpha: 0.0,
    };

    pub const fn opaque(red: u8, green: u8, blue: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha: 1.0,
        }
    }

    /// Reads `#RGB`, `#RGBA`, `#RRGGBB` and `#AARRGGBB`. The `#` is optional. Any other text is read
    /// as the Web SDK does it, which takes what looks like digits out of it.
    pub fn from_hex(text: &str) -> Option<Self> {
        Some(HexText::read(text)?.color)
    }

    pub fn with_opacity(self, opacity: f32) -> Self {
        Self {
            alpha: self.alpha * opacity.clamp(0.0, 1.0),
            ..self
        }
    }
}

struct HexText {
    color: Rgba,
    states_opacity: bool,
}

impl HexText {
    fn read(text: &str) -> Option<Self> {
        let text = text.strip_prefix('#').unwrap_or(text);
        let is_short = text.encode_utf16().count() < 5;
        let parts = if is_short {
            single_digits(text)
        } else {
            pairs_of_digits(text)
        };
        let (red, green, blue, alpha) = match parts[..] {
            [red, green, blue] => (red, green, blue, None),
            [alpha, red, green, blue] if !is_short => (red, green, blue, Some(alpha)),
            [red, green, blue, alpha, ..] => (red, green, blue, Some(alpha)),
            _ => return None,
        };
        let alpha_part = alpha.map_or(Some(0xFF), hex_part)?;
        Some(Self {
            color: Rgba {
                red: hex_part(red)?,
                green: hex_part(green)?,
                blue: hex_part(blue)?,
                alpha: f32::from(alpha_part) / 255.0,
            },
            states_opacity: alpha.is_some(),
        })
    }
}

/// What can be a digit for the Web SDK. It finds out later that most letters are none.
fn is_digit_like(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || letter == '_'
}

fn single_digits(text: &str) -> Vec<(char, char)> {
    let digits = text.chars().filter(|it| is_digit_like(*it));
    digits.map(|it| (it, it)).collect()
}

fn pairs_of_digits(text: &str) -> Vec<(char, char)> {
    let mut pairs = Vec::new();
    let mut first = None;
    for letter in text.chars() {
        first = match first {
            _ if !is_digit_like(letter) => None,
            None => Some(letter),
            Some(first) => {
                pairs.push((first, letter));
                None
            }
        };
    }
    pairs
}

/// The number before the first letter that is no digit.
fn hex_part((first, second): (char, char)) -> Option<u8> {
    let first = first.to_digit(16)?;
    let number = second.to_digit(16).map_or(first, |it| first * 0x10 + it);
    u8::try_from(number).ok()
}

impl fmt::Debug for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "#{:02X}{:02X}{:02X}@{}",
            self.red, self.green, self.blue, self.alpha
        )
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            hex: String,
            #[serde(default)]
            alpha: Value,
        }
        let wire = Wire::deserialize(deserializer)?;
        let text = HexText::read(&wire.hex)
            .ok_or_else(|| D::Error::custom(format!("not a hex colour: {}", wire.hex)))?;
        if text.states_opacity {
            return Ok(text.color);
        }
        let opacity = opacity(&wire.alpha)
            .ok_or_else(|| D::Error::custom(format!("not an opacity: {}", wire.alpha)))?;
        Ok(text.color.with_opacity(opacity))
    }
}

/// Reads an opacity as CSS does, which the Web SDK leaves it to.
fn opacity(alpha: &Value) -> Option<f32> {
    match alpha {
        Value::Null => Some(1.0),
        Value::Number(number) => Some(number.as_f64()? as f32),
        Value::String(text) => match text.trim().strip_suffix('%') {
            Some(percent) => Some(css_number(percent)? / 100.0),
            None => css_number(text.trim()),
        },
        Value::Array(items) => match &items[..] {
            [item] if !item.is_null() => opacity(item),
            _ => None,
        },
        _ => None,
    }
}

/// Unlike Rust, CSS has no words for numbers, and wants a digit after the point.
fn css_number(text: &str) -> Option<f32> {
    let is_open =
        |(_, fraction): (&str, &str)| !fraction.starts_with(|it: char| it.is_ascii_digit());
    if text.contains(|it: char| it.is_ascii_alphabetic() && !matches!(it, 'e' | 'E'))
        || text.split_once('.').is_some_and(is_open)
    {
        return None;
    }
    text.parse().ok()
}

/// A colour as the layout states it. Resolve it with [`Palette::resolve`] or
/// `SceneState::color`.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutColor {
    Themed(ThemedColor),
    /// A name to look up in the layout's `references.colors`.
    Reference(String),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ThemedColor {
    pub default: Rgba,
    #[serde(default, deserialize_with = "lossy::list")]
    pub selectors: Vec<ColorSelector>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ColorSelector {
    #[serde(flatten)]
    pub condition: Condition,
    pub color: Rgba,
}

impl ThemedColor {
    pub fn resolve(&self, environment: &Environment) -> Rgba {
        self.selectors
            .iter()
            .find(|selector| selector.condition.matches(environment))
            .map_or(self.default, |selector| selector.color)
    }
}

impl From<Rgba> for LayoutColor {
    fn from(color: Rgba) -> Self {
        Self::Themed(ThemedColor {
            default: color,
            selectors: Vec::new(),
        })
    }
}

impl<'de> Deserialize<'de> for LayoutColor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Themed(ThemedColor),
            Reference { name: String },
        }
        Ok(match Wire::deserialize(deserializer)? {
            Wire::Themed(color) => Self::Themed(color),
            Wire::Reference { name } => Self::Reference(name),
        })
    }
}

/// The colour of a part that names none: the Web SDK does not paint it.
pub(super) fn unpainted() -> LayoutColor {
    Rgba::TRANSPARENT.into()
}

/// The colour of an icon or a switch. The Web SDK draws them black if their colour is written in a
/// way that it does not know.
pub(super) fn or_unpainted<'de, D: Deserializer<'de>>(d: D) -> Result<LayoutColor, D::Error> {
    stated(d, Rgba::BLACK)
}

/// The colour of a bar, which the Web SDK does not draw in that case.
pub(super) fn of_a_bar<'de, D: Deserializer<'de>>(d: D) -> Result<LayoutColor, D::Error> {
    stated(d, Rgba::TRANSPARENT)
}

fn stated<'de, D: Deserializer<'de>>(d: D, unknown: Rgba) -> Result<LayoutColor, D::Error> {
    let value = Value::deserialize(d)?;
    if value.is_null() {
        return Ok(unpainted());
    }
    let is_written = value["default"]["hex"].is_string();
    match LayoutColor::deserialize(value) {
        Err(_) if is_written => Ok(unknown.into()),
        color => color.map_err(D::Error::custom),
    }
}

/// The named colours of a layout.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(transparent)]
pub struct Palette(#[serde(deserialize_with = "lossy::map")] pub IndexMap<String, ThemedColor>);

impl Palette {
    /// A name the palette does not hold resolves to black, as on every Airship
    /// platform.
    pub fn resolve(&self, color: &LayoutColor, environment: &Environment) -> Rgba {
        match color {
            LayoutColor::Themed(color) => color.resolve(environment),
            LayoutColor::Reference(name) => self.named(name, environment).unwrap_or(Rgba::BLACK),
        }
    }

    pub fn named(&self, name: &str, environment: &Environment) -> Option<Rgba> {
        Some(self.0.get(name)?.resolve(environment))
    }
}
