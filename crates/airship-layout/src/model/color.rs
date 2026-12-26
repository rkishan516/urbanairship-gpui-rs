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

    /// Reads `#RGB`, `#RGBA`, `#RRGGBB` and `#AARRGGBB`. The `#` is optional.
    pub fn from_hex(text: &str) -> Option<Self> {
        let digits: Vec<u8> = digits(text)
            .chars()
            .map(|it| Some(it.to_digit(16)? as u8))
            .collect::<Option<_>>()?;
        let one = |at: usize| digits[at] * 0x11;
        let two = |at: usize| digits[at] * 0x10 + digits[at + 1];
        let (red, green, blue, alpha) = match digits.len() {
            3 => (one(0), one(1), one(2), 0xFF),
            4 => (one(0), one(1), one(2), one(3)),
            // The Web SDK does not look at a seventh digit.
            6 | 7 => (two(0), two(2), two(4), 0xFF),
            8 => (two(2), two(4), two(6), two(0)),
            _ => return None,
        };
        Some(Self {
            red,
            green,
            blue,
            alpha: f32::from(alpha) / 255.0,
        })
    }

    pub fn with_opacity(self, opacity: f32) -> Self {
        Self {
            alpha: self.alpha * opacity.clamp(0.0, 1.0),
            ..self
        }
    }
}

fn digits(hex: &str) -> &str {
    hex.trim().trim_matches('#')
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
        let color = Self::from_hex(&wire.hex)
            .ok_or_else(|| D::Error::custom(format!("not a hex colour: {}", wire.hex)))?;
        if matches!(digits(&wire.hex).len(), 4 | 8) {
            return Ok(color);
        }
        let opacity = opacity(&wire.alpha)
            .ok_or_else(|| D::Error::custom(format!("not an opacity: {}", wire.alpha)))?;
        Ok(color.with_opacity(opacity))
    }
}

/// Reads an opacity as CSS does, which the Web SDK leaves it to.
fn opacity(alpha: &Value) -> Option<f32> {
    let opacity = match alpha {
        Value::Null => 1.0,
        Value::Number(number) => number.as_f64()? as f32,
        Value::String(text) => match text.trim().strip_suffix('%') {
            Some(percent) => percent.parse::<f32>().ok()? / 100.0,
            None => text.trim().parse().ok()?,
        },
        Value::Array(items) if items.len() == 1 => return opacity(&items[0]),
        _ => return None,
    };
    opacity.is_finite().then_some(opacity)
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
