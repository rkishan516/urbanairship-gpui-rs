//! Colours and the selectors that pick one for an environment.

use std::fmt;

use indexmap::IndexMap;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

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

    /// Reads `#RRGGBB` or `#AARRGGBB`. The `#` is optional.
    pub fn from_hex(text: &str) -> Option<Self> {
        let digits = text.trim().trim_start_matches('#');
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let bits = u32::from_str_radix(digits, 16).ok()?;
        let [first, red, green, blue] = bits.to_be_bytes();
        let alpha = match digits.len() {
            6 => 1.0,
            8 => f32::from(first) / 255.0,
            _ => return None,
        };
        Some(Self {
            red,
            green,
            blue,
            alpha,
        })
    }

    pub fn with_opacity(self, opacity: f32) -> Self {
        Self {
            alpha: self.alpha * opacity.clamp(0.0, 1.0),
            ..self
        }
    }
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
            alpha: Option<f32>,
        }
        let wire = Wire::deserialize(deserializer)?;
        let color = Self::from_hex(&wire.hex)
            .ok_or_else(|| D::Error::custom(format!("not a hex colour: {}", wire.hex)))?;
        Ok(color.with_opacity(wire.alpha.unwrap_or(1.0)))
    }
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

pub(super) fn or_unpainted<'de, D: Deserializer<'de>>(d: D) -> Result<LayoutColor, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_else(unpainted))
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
