//! Form controllers and inputs.

use std::sync::Arc;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::form::{
    AttributeName, AttributeValue, EmailRegistration, RegistrationOverrides, SmsLocale, Validation,
    ValidationMode,
};
use super::graphic::{Background, Bindings, Icon, Override, ToggleStyle};
use super::inference::AiInference;
use super::outcome::Outcomes;
use super::preset;
use super::style::{TextAppearance, length};
use super::view::{EnableBehavior, View};
use crate::{lossy, name};

/// Collects the answers of the inputs below it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FormController {
    /// `undefined` if the layout has none.
    #[serde(default = "name::undefined", deserialize_with = "name::text_of")]
    pub identifier: String,
    #[serde(flatten)]
    pub kind: FormKind,
    /// `submit_event` on a form that reports by itself. Absent on a form whose
    /// answers go to the form around it.
    #[serde(default, deserialize_with = "submit")]
    pub submit: Option<String>,
    /// Copied into reports.
    #[serde(default, deserialize_with = "lossy::field")]
    pub response_type: Option<String>,
    /// `form_enabled`. A scene does not go by it, nor does the Web SDK.
    #[serde(default, rename = "form_enabled", deserialize_with = "lossy::list")]
    pub enable_behaviors: Vec<EnableBehavior>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub validation_mode: ValidationMode,
    #[serde(default, deserialize_with = "lossy::field")]
    pub registration_overrides: RegistrationOverrides,
    pub view: Arc<View>,
}

/// To the Web SDK, a form reports by itself as soon as `submit` says anything at all.
fn submit<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Null | Value::Bool(false) => None,
        Value::Number(it) if it.as_f64() == Some(0.0) => None,
        Value::String(it) => Some(it).filter(|it| !it.is_empty()),
        other => Some(other.to_string()),
    })
}

impl FormController {
    pub fn is_child(&self) -> bool {
        self.submit.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type")]
pub enum FormKind {
    #[serde(rename = "form_controller")]
    Form,
    #[serde(rename = "nps_form_controller")]
    Nps {
        /// Identifier of the score input that holds the rating.
        #[serde(default, rename = "nps_identifier", deserialize_with = "lossy::field")]
        score_id: Option<String>,
    },
}

impl FormKind {
    /// The score input that holds the rating. An NPS form that names none is a
    /// form like any other.
    pub fn score_id(&self) -> Option<&str> {
        match self {
            Self::Form => None,
            Self::Nps { score_id } => score_id.as_deref(),
        }
    }

    /// The value of `type` in the state that views see.
    pub fn as_str(&self) -> &'static str {
        match self.score_id() {
            Some(_) => "nps",
            None => "form",
        }
    }
}

/// A multiple choice answer.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CheckboxController {
    /// `undefined` if the layout has none.
    #[serde(default = "name::undefined", deserialize_with = "name::text_of")]
    pub identifier: String,
    #[serde(default, deserialize_with = "lossy::field")]
    pub min_selection: Option<usize>,
    /// A scene does not go by it, nor does the Web SDK.
    #[serde(default, deserialize_with = "lossy::field")]
    pub max_selection: Option<usize>,
    #[serde(flatten)]
    pub validation: Validation,
    pub view: Arc<View>,
}

/// A single choice or score answer.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChoiceController {
    /// `undefined` if the layout has none.
    #[serde(default = "name::undefined", deserialize_with = "name::text_of")]
    pub identifier: String,
    #[serde(default, deserialize_with = "lossy::field")]
    pub attribute_name: AttributeName,
    #[serde(flatten)]
    pub validation: Validation,
    pub view: Arc<View>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Checkbox {
    /// Tells apart two options that report the same value.
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: Option<String>,
    #[serde(default)]
    pub reporting_value: Value,
    pub style: ToggleStyle,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RadioInput {
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: Option<String>,
    pub reporting_value: Value,
    #[serde(default, deserialize_with = "lossy::field")]
    pub attribute_value: Option<AttributeValue>,
    #[serde(deserialize_with = "radio_style")]
    pub style: ToggleStyle,
}

fn radio_style<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ToggleStyle, D::Error> {
    lossy::tagged(deserializer, &["switch"], "checkbox")
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Toggle {
    /// `undefined` if the layout has none.
    #[serde(default = "name::undefined", deserialize_with = "name::text_of")]
    pub identifier: String,
    pub style: ToggleStyle,
    #[serde(default, deserialize_with = "lossy::field")]
    pub attribute_name: AttributeName,
    #[serde(default, deserialize_with = "lossy::field")]
    pub attribute_value: Option<AttributeValue>,
    #[serde(flatten)]
    pub validation: Validation,
}

/// A selectable area with a view of its own as content.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ToggleLayout {
    /// `undefined` if the layout has none.
    #[serde(default = "name::undefined", deserialize_with = "name::text_of")]
    pub identifier: String,
    #[serde(flatten)]
    pub kind: ToggleLayoutKind,
    #[serde(default, deserialize_with = "lossy::field")]
    pub on_toggle_on: Outcomes,
    #[serde(default, deserialize_with = "lossy::field")]
    pub on_toggle_off: Outcomes,
    pub view: Arc<View>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub backgrounds: Vec<Background>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type")]
pub enum ToggleLayoutKind {
    /// An input of its own, like [`Toggle`].
    #[serde(rename = "basic_toggle_layout")]
    Basic {
        #[serde(default, deserialize_with = "lossy::field")]
        attribute_name: AttributeName,
        #[serde(default, deserialize_with = "lossy::field")]
        attribute_value: Option<AttributeValue>,
        #[serde(flatten)]
        validation: Validation,
    },
    /// An option of the checkbox controller above it.
    #[serde(rename = "checkbox_toggle_layout")]
    Checkbox {
        /// Null if the layout has none.
        #[serde(default)]
        reporting_value: Value,
    },
    /// An option of the radio controller above it.
    #[serde(rename = "radio_input_toggle_layout")]
    Radio {
        reporting_value: Value,
        #[serde(default, deserialize_with = "lossy::field")]
        attribute_value: Option<AttributeValue>,
    },
    /// An option of the score controller above it.
    #[serde(rename = "score_toggle_layout")]
    Score {
        reporting_value: Value,
        #[serde(default, deserialize_with = "lossy::field")]
        attribute_value: Option<AttributeValue>,
    },
}

/// A row of numbers to pick one from.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Score {
    /// `undefined` if the layout has none.
    #[serde(default = "name::undefined", deserialize_with = "name::text_of")]
    pub identifier: String,
    #[serde(deserialize_with = "score_style")]
    pub style: ScoreStyle,
    #[serde(default, deserialize_with = "lossy::field")]
    pub attribute_name: AttributeName,
    #[serde(flatten)]
    pub validation: Validation,
}

/// The Web SDK shows nothing of a score without both bindings, or without a look for the numbers that
/// nobody picked. It misses the look of the picked one only at a click.
fn score_style<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ScoreStyle, D::Error> {
    let mut value = Value::deserialize(deserializer)?;
    let bindings = &value["bindings"];
    if bindings["selected"].is_null() || bindings["unselected"].is_null() {
        return Err(D::Error::custom("the score lacks a binding"));
    }
    let has_look = !bindings["unselected"]["text_appearance"].is_null();
    if let Value::Object(style) = &mut value {
        let start = style.remove("start").and_then(primitive);
        let end = style.remove("end").and_then(primitive);
        if let Some((first, last)) = start.zip(end) {
            let ends = ends(&first, &last).map_err(D::Error::custom)?;
            if let Some((first, last)) = ends {
                style.extend([("start".into(), first.into()), ("end".into(), last.into())]);
            }
        }
    }
    let style: ScoreStyle = lossy::tagged(value, &[], "number_range").map_err(D::Error::custom)?;
    if !has_look && style.numbers().is_some_and(|mut it| it.next().is_some()) {
        return Err(D::Error::custom("the numbers lack a text_appearance"));
    }
    Ok(style)
}

/// The first and the last number of a score, if it has any. The Web SDK counts from `start` in a
/// JavaScript loop, which reads texts as numbers, but compares two texts as texts.
fn ends(start: &Value, end: &Value) -> Result<Option<(f64, f64)>, &'static str> {
    /// The most items of a JavaScript array.
    const MOST_ITEMS: f64 = u32::MAX as f64;
    /// From here on, one more is the same number.
    const LARGEST: f64 = 9_007_199_254_740_992.;
    let Some((first, mut last)) = number(start).zip(number(end)) else {
        return Ok(None);
    };
    if let (Value::String(start), Value::String(end)) = (start, end) {
        if start > end {
            return Ok(None);
        }
        last = last.max(first);
    }
    if first > last {
        return Ok(None);
    }
    if last - first >= MOST_ITEMS || last >= LARGEST || first <= -LARGEST {
        return Err("the score has no end of numbers");
    }
    Ok(Some((first, last)))
}

/// What JavaScript compares and counts with. A list stands for the text of its only item.
fn primitive(value: Value) -> Option<Value> {
    match value {
        Value::Array(mut items) if items.len() < 2 => {
            let text = match items.pop().map(primitive) {
                None | Some(Some(Value::Null)) => String::new(),
                Some(Some(Value::String(text))) => text,
                Some(item) => item?.to_string(),
            };
            Some(text.into())
        }
        Value::Array(_) | Value::Object(_) => None,
        other => Some(other),
    }
}

/// What JavaScript takes off the ends of a text.
fn is_space(it: char) -> bool {
    it == '\u{feff}' || (it.is_whitespace() && it != '\u{85}')
}

/// `Number(value)` of JavaScript.
fn number(value: &Value) -> Option<f64> {
    let text = match value {
        Value::Null => return Some(0.),
        Value::Bool(it) => return Some(f64::from(u8::from(*it))),
        Value::Number(it) => return it.as_f64(),
        Value::String(text) => text.trim_matches(is_space),
        _ => return None,
    };
    if text.is_empty() {
        return Some(0.);
    }
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        let digits = text.get(..2).filter(|it| it.eq_ignore_ascii_case(prefix));
        if digits.is_some() {
            let digits = &text[2..];
            let is_plain = digits.chars().all(|it| it.is_digit(radix));
            return u64::from_str_radix(digits, radix)
                .ok()
                .filter(|_| is_plain)
                .map(|it| it as f64);
        }
    }
    match text.trim_start_matches(['+', '-']) {
        "Infinity" => {}
        // Rust knows more names of numbers than JavaScript.
        it if it.contains(|it: char| it.is_alphabetic() && !matches!(it, 'e' | 'E')) => {
            return None;
        }
        _ => {}
    }
    text.parse().ok()
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ScoreStyle {
    /// See [`ScoreStyle::numbers`] for `start` and `end`.
    NumberRange {
        #[serde(default, deserialize_with = "lossy::field")]
        start: Option<f64>,
        #[serde(default, deserialize_with = "lossy::field")]
        end: Option<f64>,
        #[serde(default, deserialize_with = "length")]
        spacing: f64,
        bindings: Bindings,
        /// Absent keeps all numbers on one line.
        #[serde(default, deserialize_with = "lossy::field")]
        wrapping: Option<ScoreWrapping>,
    },
}

impl ScoreStyle {
    /// The numbers to pick from. There are none in a layout that leaves out the
    /// first or the last one, as on the web. Each is the one before and one more, so that a `start` of
    /// 0.002 comes to 8.001999999999999, as in the loop of the Web SDK.
    pub fn numbers(&self) -> Option<impl Iterator<Item = f64> + use<>> {
        let Self::NumberRange { start, end, .. } = self;
        let end = (*end)?;
        let numbers = std::iter::successors(Some((*start)?), |it| Some(it + 1.));
        Some(numbers.take_while(move |it| *it <= end))
    }

    /// One of the numbers as JavaScript writes it, which the user sees and an attribute gets.
    pub fn text_of(number: f64) -> String {
        if number != 0. && number.abs() < 1e-6 {
            format!("{number:e}")
        } else {
            // Without the sign of a zero.
            (number + 0.).to_string()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ScoreWrapping {
    #[serde(deserialize_with = "length")]
    pub line_spacing: f64,
    #[serde(deserialize_with = "lossy::field")]
    pub max_items_per_line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TextInput {
    /// `undefined` if the layout has none.
    #[serde(default = "name::undefined", deserialize_with = "name::text_of")]
    pub identifier: String,
    #[serde(default, deserialize_with = "lossy::field")]
    pub input_type: TextInputType,
    #[serde(default, rename = "place_holder", deserialize_with = "lossy::field")]
    pub placeholder: Option<String>,
    #[serde(deserialize_with = "lossy::field")]
    pub text_appearance: TextAppearance,
    #[serde(default, deserialize_with = "lossy::field")]
    pub attribute_name: AttributeName,
    #[serde(default, deserialize_with = "lossy::field")]
    pub icon_end: Option<InputIcon>,
    /// Email only. Registers the address when the form is submitted.
    #[serde(default, deserialize_with = "lossy::field")]
    pub email_registration: Option<EmailRegistration>,
    /// SMS only. The first one is preselected.
    #[serde(default, deserialize_with = "lossy::list")]
    pub locales: Vec<SmsLocale>,
    /// Reports that there is an answer, without the answer.
    #[serde(default, deserialize_with = "lossy::field")]
    pub redact_input: bool,
    #[serde(flatten)]
    pub validation: Validation,
    #[serde(default, rename = "view_overrides", deserialize_with = "lossy::field")]
    pub overrides: TextInputOverrides,
    /// What a model of the app is to derive from the text. Number, text and
    /// multiline inputs only.
    #[serde(default, deserialize_with = "lossy::field")]
    pub ai_inference: Option<AiInference>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct TextInputOverrides {
    #[serde(deserialize_with = "lossy::list")]
    pub icon_end: Vec<Override<InputIcon>>,
}

/// An icon at the end of a text input.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct InputIcon {
    pub icon: Icon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextInputType {
    Email,
    Number,
    /// Also for a type that this version does not know.
    #[default]
    Text,
    TextMultiline,
    Sms,
}

/// A single choice from a menu.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Dropdown {
    /// `undefined` if the layout has none.
    #[serde(default = "name::undefined", deserialize_with = "name::text_of")]
    pub identifier: String,
    #[serde(default, rename = "place_holder", deserialize_with = "lossy::field")]
    pub placeholder: Option<String>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub text_appearance: TextAppearance,
    /// In layout order. The order to show is `SceneState::item_order`.
    #[serde(deserialize_with = "options")]
    pub options: Vec<DropdownOption>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub randomize_options: bool,
    /// Reporting value of the option that is selected at first.
    #[serde(default)]
    pub default_value: Option<Value>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub attribute_name: AttributeName,
    #[serde(flatten)]
    pub validation: Validation,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DropdownOption {
    /// Null if the layout has none.
    #[serde(default)]
    pub reporting_value: Value,
    #[serde(default, deserialize_with = "lossy::field")]
    pub label: String,
    #[serde(default, deserialize_with = "lossy::field")]
    pub r#ref: Option<String>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub refs: Vec<String>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub attribute_value: Option<AttributeValue>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub order: Option<f64>,
}

/// An object names a preset when its `type` says so and carries the options
/// otherwise, which is how the Web SDK reads it. Android also takes the options
/// or the name of a preset by themselves.
fn options<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<DropdownOption>, D::Error> {
    use serde::de::Error;

    let listed = |options: Value| lossy::list(options).map_err(D::Error::custom);
    match Value::deserialize(d)? {
        Value::String(preset) => Ok(preset::options(&preset)),
        options @ Value::Array(_) => listed(options),
        Value::Object(mut wire) if wire.get("type").is_some_and(|it| it == "preset") => {
            match wire.remove("preset") {
                Some(Value::String(preset)) => Ok(preset::options(&preset)),
                _ => Ok(Vec::new()),
            }
        }
        Value::Object(mut wire) => match wire.remove("options") {
            Some(options) if !options.is_null() => listed(options),
            _ => Err(D::Error::missing_field("options")),
        },
        _ => Err(D::Error::custom(
            "options that are neither a list nor a preset",
        )),
    }
}
