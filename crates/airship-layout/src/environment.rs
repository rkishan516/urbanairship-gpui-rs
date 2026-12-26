//! The host environment a layout adapts to, and the conditions that test it.

use indexmap::IndexMap;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

use crate::predicate::json_equal;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    #[default]
    Web,
    Android,
    Ios,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Android => "android",
            Self::Ios => "ios",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowSize {
    Small,
    Medium,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    Portrait,
    Landscape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayoutDirection {
    #[default]
    LeftToRight,
    RightToLeft,
}

/// Lengths of the longer side of the window, in logical pixels, at which the size class changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Breakpoints {
    pub medium: f64,
    pub large: f64,
}

impl Default for Breakpoints {
    /// The web SDK's `displayBreakpoints` defaults.
    fn default() -> Self {
        Self {
            medium: 1024.0,
            large: 1920.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Extent {
    pub width: f64,
    pub height: f64,
}

/// What the host knows about the window that shows the layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
    /// The platform that `platform` selectors and overrides are matched
    /// against. Scenes built for web target this SDK, so the default is web.
    pub platform: Platform,
    /// Leave false to ignore the system theme.
    pub dark_mode: bool,
    /// 1.0 is the unscaled size.
    pub text_scale: f64,
    pub direction: LayoutDirection,
    /// BCP 47 tag, for example `en-US`.
    pub locale: String,
    pub window: Extent,
    /// Size of the scene itself, once it is laid out.
    pub frame: Option<Extent>,
    pub breakpoints: Breakpoints,
    /// Values computed from the layout's `environment_state`. The host leaves
    /// this empty and `AirshipLayout::environment` fills it.
    pub conditions: Map<String, Value>,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            platform: Platform::Web,
            dark_mode: false,
            text_scale: 1.0,
            direction: LayoutDirection::LeftToRight,
            locale: "en".to_owned(),
            window: Extent {
                width: 1280.0,
                height: 800.0,
            },
            frame: None,
            breakpoints: Breakpoints::default(),
            conditions: Map::new(),
        }
    }
}

impl Environment {
    pub fn window_size(&self) -> WindowSize {
        let longer = self.window.width.max(self.window.height);
        if longer >= self.breakpoints.large {
            WindowSize::Large
        } else if longer >= self.breakpoints.medium {
            WindowSize::Medium
        } else {
            WindowSize::Small
        }
    }

    pub fn orientation(&self) -> Orientation {
        if self.window.width > self.window.height {
            Orientation::Landscape
        } else {
            Orientation::Portrait
        }
    }

    pub fn is_rtl(&self) -> bool {
        self.direction == LayoutDirection::RightToLeft
    }

    /// The `$environment` object that predicates read.
    pub fn to_payload(&self) -> Value {
        let mut locale = Map::new();
        locale.insert("identifier".into(), json!(self.locale));
        let mut parts = self.locale.split(['-', '_']);
        if let Some(language) = parts.next().filter(|part| !part.is_empty()) {
            locale.insert("language".into(), json!(language));
        }
        // A four letter part is a script, not a region.
        if let Some(region) = parts.find(|part| matches!(part.len(), 2 | 3)) {
            locale.insert("region".into(), json!(region));
        }
        json!({
            "platform": self.platform,
            "dark_mode": self.dark_mode,
            "text_scale": self.text_scale,
            "layout_direction": if self.is_rtl() { "rtl" } else { "ltr" },
            "locale": locale,
            "window": { "size": self.window_size(), "orientation": self.orientation() },
            "conditions": self.conditions,
        })
    }
}

/// The tests that a selector applies. Every stated test must pass.
///
/// Decoding is strict on purpose. A selector with an unknown value, or with null, is dropped
/// by its list, because reading it as "any" would make it match too much.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct Condition {
    #[serde(default, deserialize_with = "stated")]
    pub platform: Option<Platform>,
    #[serde(default, deserialize_with = "stated")]
    pub dark_mode: Option<bool>,
    #[serde(default, deserialize_with = "stated")]
    pub window_size: Option<WindowSize>,
    #[serde(default, deserialize_with = "stated")]
    pub orientation: Option<Orientation>,
    #[serde(default, deserialize_with = "named_values")]
    pub environment_conditions: IndexMap<String, Value>,
}

/// Decodes a value that may be left out, but not be null.
fn stated<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// The Web SDK goes through what the value consists of, which is nothing for most odd values.
fn named_values<'de, D: Deserializer<'de>>(d: D) -> Result<IndexMap<String, Value>, D::Error> {
    match Value::deserialize(d)? {
        Value::Object(values) => Ok(values.into_iter().collect()),
        Value::Array(items) if !items.is_empty() => Err(D::Error::custom("a list")),
        Value::String(text) if !text.is_empty() => Err(D::Error::custom("a text")),
        _ => Ok(IndexMap::new()),
    }
}

impl Condition {
    pub fn matches(&self, environment: &Environment) -> bool {
        self.platform.is_none_or(|it| it == environment.platform)
            && self.dark_mode.is_none_or(|it| it == environment.dark_mode)
            && self
                .window_size
                .is_none_or(|it| it == environment.window_size())
            && self
                .orientation
                .is_none_or(|it| it == environment.orientation())
            && self.environment_conditions.iter().all(|(name, value)| {
                environment
                    .conditions
                    .get(name)
                    .is_some_and(|it| json_equal(it, value, false))
            })
    }
}

/// An inclusive range.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
pub struct LengthRange {
    pub at_least: Option<f64>,
    pub at_most: Option<f64>,
}

impl LengthRange {
    pub fn contains(&self, length: f64) -> bool {
        self.at_least.is_none_or(|min| length >= min)
            && self.at_most.is_none_or(|max| length <= max)
    }
}

/// One candidate value of a named environment condition.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EnvironmentConditionSelector {
    pub platform: Option<Platform>,
    pub dark_mode: Option<bool>,
    pub window_size: Option<WindowSize>,
    pub orientation: Option<Orientation>,
    pub window_width: Option<LengthRange>,
    pub window_height: Option<LengthRange>,
    pub safe_window_width: Option<LengthRange>,
    pub safe_window_height: Option<LengthRange>,
    pub frame_width: Option<LengthRange>,
    pub frame_height: Option<LengthRange>,
    pub value: Value,
}

impl EnvironmentConditionSelector {
    pub fn matches(&self, environment: &Environment) -> bool {
        let fits = |range: Option<LengthRange>, length: Option<f64>| {
            range.is_none_or(|range| length.is_some_and(|length| range.contains(length)))
        };
        let window = environment.window;
        let frame = environment.frame;
        self.platform.is_none_or(|it| it == environment.platform)
            && self.dark_mode.is_none_or(|it| it == environment.dark_mode)
            && self
                .window_size
                .is_none_or(|it| it == environment.window_size())
            && self
                .orientation
                .is_none_or(|it| it == environment.orientation())
            && fits(self.window_width, Some(window.width))
            && fits(self.window_height, Some(window.height))
            // A desktop window has no unsafe area.
            && fits(self.safe_window_width, Some(window.width))
            && fits(self.safe_window_height, Some(window.height))
            && fits(self.frame_width, frame.map(|it| it.width))
            && fits(self.frame_height, frame.map(|it| it.height))
    }
}
