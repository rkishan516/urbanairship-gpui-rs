//! The JSON predicate subset that layouts use for visibility, overrides,
//! triggers and branching.

use std::cmp::Ordering;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::version::VersionMatcher;

/// A test on a JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum Predicate {
    And(Vec<Predicate>),
    Or(Vec<Predicate>),
    Not(Box<Predicate>),
    Match(JsonMatcher),
}

/// Reads one value by path and tests it.
#[derive(Debug, Clone, PartialEq)]
pub struct JsonMatcher {
    /// `scope` followed by `key`.
    pub path: Vec<String>,
    pub ignore_case: bool,
    pub value: ValueMatcher,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ValueMatcher {
    Equals(Value),
    Range {
        at_least: Option<f64>,
        at_most: Option<f64>,
    },
    IsPresent(bool),
    Version(VersionMatcher),
    ArrayLength(Box<Predicate>),
    ArrayContains {
        predicate: Box<Predicate>,
        index: Option<usize>,
    },
    StringBegins(String),
    StringEnds(String),
    StringContains(String),
}

impl Predicate {
    pub fn matches(&self, value: &Value) -> bool {
        match self {
            Self::And(all) => all.iter().all(|it| it.matches(value)),
            Self::Or(any) => any.iter().any(|it| it.matches(value)),
            Self::Not(inner) => !inner.matches(value),
            Self::Match(matcher) => matcher.matches(value),
        }
    }

    pub fn from_value(value: &Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("predicate is not an object")?;
        let group = |value: &Value| -> Result<Vec<Self>, String> {
            value
                .as_array()
                .ok_or("predicate group is not an array")?
                .iter()
                .map(Self::from_value)
                .collect()
        };
        if let Some(all) = object.get("and") {
            return Ok(Self::And(group(all)?));
        }
        if let Some(any) = object.get("or") {
            return Ok(Self::Or(group(any)?));
        }
        if let Some(inner) = object.get("not") {
            let inner = match inner.as_array().map(Vec::as_slice) {
                None => inner,
                Some([only]) => only,
                Some(_) => return Err("not takes one predicate".into()),
            };
            return Ok(Self::Not(Box::new(Self::from_value(inner)?)));
        }
        JsonMatcher::from_object(object).map(Self::Match)
    }
}

impl<'de> Deserialize<'de> for Predicate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::from_value(&Value::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

impl JsonMatcher {
    pub fn matches(&self, value: &Value) -> bool {
        self.value
            .matches(value_at(value, &self.path), self.ignore_case)
    }

    fn from_object(object: &Map<String, Value>) -> Result<Self, String> {
        let mut path = Vec::new();
        match object.get("scope") {
            None | Some(Value::Null) => {}
            Some(Value::String(only)) => path.push(only.clone()),
            Some(Value::Array(parts)) => {
                for part in parts {
                    path.push(
                        part.as_str()
                            .ok_or("scope part is not a string")?
                            .to_owned(),
                    );
                }
            }
            Some(_) => return Err("scope is not an array".into()),
        }
        if let Some(key) = object.get("key").and_then(Value::as_str) {
            path.push(key.to_owned());
        }
        Ok(Self {
            path,
            ignore_case: object.get("ignore_case") == Some(&Value::Bool(true)),
            value: ValueMatcher::from_value(object.get("value").ok_or("predicate has no value")?)?,
        })
    }
}

/// Follows object keys. A missing step reads as null.
pub fn value_at<'a>(value: &'a Value, path: &[String]) -> &'a Value {
    path.iter().fold(value, |value, key| &value[key.as_str()])
}

impl ValueMatcher {
    fn from_value(value: &Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("value matcher is not an object")?;
        let text = |key: &str| object.get(key).and_then(Value::as_str).map(str::to_owned);
        let number = |key: &str| object.get(key).and_then(Value::as_f64);
        let predicate = |key: &str| -> Option<Result<Box<Predicate>, String>> {
            Some(Predicate::from_value(object.get(key)?).map(Box::new))
        };
        if let Some(expected) = object.get("equals") {
            return Ok(Self::Equals(expected.clone()));
        }
        let (at_least, at_most) = (number("at_least"), number("at_most"));
        if at_least.is_some() || at_most.is_some() {
            return Ok(Self::Range { at_least, at_most });
        }
        if let Some(present) = object.get("is_present").and_then(Value::as_bool) {
            return Ok(Self::IsPresent(present));
        }
        if let Some(constraint) = text("version_matches").or_else(|| text("version")) {
            return VersionMatcher::parse(&constraint)
                .map(Self::Version)
                .ok_or_else(|| format!("not a version constraint: {constraint}"));
        }
        if let Some(length) = predicate("array_length") {
            return Ok(Self::ArrayLength(length?));
        }
        if let Some(contains) = predicate("array_contains") {
            let index = object.get("index").and_then(Value::as_u64);
            return Ok(Self::ArrayContains {
                predicate: contains?,
                index: index.and_then(|index| usize::try_from(index).ok()),
            });
        }
        text("string_begins")
            .map(Self::StringBegins)
            .or_else(|| text("string_ends").map(Self::StringEnds))
            .or_else(|| text("string_contains").map(Self::StringContains))
            .ok_or_else(|| "unknown value matcher".into())
    }

    fn matches(&self, value: &Value, ignore_case: bool) -> bool {
        let text = |test: fn(&str, &str) -> bool, expected: &str| {
            value.as_str().is_some_and(|value| {
                if ignore_case {
                    test(&fold(value), &fold(expected))
                } else {
                    test(value, expected)
                }
            })
        };
        match self {
            Self::Equals(expected) => json_equal(value, expected, ignore_case),
            Self::Range { at_least, at_most } => value.as_f64().is_some_and(|number| {
                at_least.is_none_or(|min| number >= min) && at_most.is_none_or(|max| number <= max)
            }),
            Self::IsPresent(present) => *present != value.is_null(),
            Self::Version(matcher) => value.as_str().is_some_and(|it| matcher.matches(it)),
            Self::ArrayLength(predicate) => value
                .as_array()
                .is_some_and(|items| predicate.matches(&Value::from(items.len()))),
            Self::ArrayContains { predicate, index } => {
                value.as_array().is_some_and(|items| match index {
                    Some(index) => items.get(*index).is_some_and(|it| predicate.matches(it)),
                    None => items.iter().any(|it| predicate.matches(it)),
                })
            }
            Self::StringBegins(prefix) => text(|a, b| a.starts_with(b), prefix),
            Self::StringEnds(suffix) => text(|a, b| a.ends_with(b), suffix),
            Self::StringContains(part) => text(|a, b| a.contains(b), part),
        }
    }
}

/// Compares JSON by value, so `1` equals `1.0`.
pub(crate) fn json_equal(left: &Value, right: &Value, ignore_case: bool) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => {
            a == b
                || a.as_f64()
                    .zip(b.as_f64())
                    .is_some_and(|(a, b)| a.partial_cmp(&b) == Some(Ordering::Equal))
        }
        (Value::String(a), Value::String(b)) if ignore_case => fold(a) == fold(b),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| json_equal(a, b, ignore_case))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| json_equal(a, b, ignore_case)))
        }
        _ => left == right,
    }
}

/// Drops case and diacritics.
fn fold(text: &str) -> String {
    text.nfd()
        .filter(|it| !is_combining_mark(*it))
        .flat_map(char::to_lowercase)
        .collect()
}

/// A candidate that applies while its predicate matches. A missing predicate
/// always matches.
pub(crate) fn applies(predicate: Option<&Predicate>, state: &Value) -> bool {
    predicate.is_none_or(|it| it.matches(state))
}
