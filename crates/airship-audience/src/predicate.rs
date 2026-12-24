//! The JSON predicate language shared by audiences, automation triggers and scene view overrides.

use std::borrow::Cow;

use airship_core::{Error, Result};
use serde::Deserialize;
use serde_json::Value;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::{
    json::{boolean, integer, invalid, list, object, optional, required, string, strings},
    version::VersionMatcher,
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "Value")]
pub enum JsonPredicate {
    Matcher(JsonMatcher),
    And(Vec<JsonPredicate>),
    Or(Vec<JsonPredicate>),
    Not(Box<JsonPredicate>),
}

impl JsonPredicate {
    pub fn parse(json: &Value) -> Result<Self> {
        let map = object(json)?;
        if let Some(children) = map.get("and") {
            return list(children, Self::parse).map(Self::And);
        }
        if let Some(children) = map.get("or") {
            return list(children, Self::parse).map(Self::Or);
        }
        if let Some(child) = map.get("not") {
            let child = match child.as_array().map(Vec::as_slice) {
                Some([child]) => child,
                Some(_) => return Err(invalid("exactly one predicate in `not`", child)),
                None => child,
            };
            return Self::parse(child).map(|child| Self::Not(Box::new(child)));
        }
        JsonMatcher::parse(json).map(Self::Matcher)
    }

    pub fn matches(&self, json: &Value) -> bool {
        match self {
            Self::Matcher(matcher) => matcher.matches(json),
            Self::And(children) => children.iter().all(|child| child.matches(json)),
            Self::Or(children) => children.iter().any(|child| child.matches(json)),
            Self::Not(child) => !child.matches(json),
        }
    }
}

impl TryFrom<Value> for JsonPredicate {
    type Error = Error;

    fn try_from(json: Value) -> Result<Self> {
        Self::parse(&json)
    }
}

/// Applies a [`ValueMatcher`] to the value found at a path.
#[derive(Debug, Clone, PartialEq)]
pub struct JsonMatcher {
    /// `scope` followed by `key`. Empty matches the whole document.
    pub path: Vec<String>,
    pub value: ValueMatcher,
    /// Compares strings without regard to case or accents.
    pub ignore_case: bool,
}

impl JsonMatcher {
    pub fn parse(json: &Value) -> Result<Self> {
        let map = object(json)?;
        let mut path = match optional(map, "scope") {
            None => Vec::new(),
            Some(Value::String(scope)) => vec![scope.clone()],
            Some(scopes) => strings(scopes)?,
        };
        if let Some(key) = optional(map, "key") {
            path.push(string(key)?);
        }
        Ok(Self {
            path,
            value: ValueMatcher::parse(required(map, "value")?)?,
            ignore_case: map.get("ignore_case") == Some(&Value::Bool(true)),
        })
    }

    pub fn matches(&self, json: &Value) -> bool {
        let found = self
            .path
            .iter()
            .try_fold(json, |json, segment| match json {
                Value::Object(map) => map.get(segment),
                Value::Array(items) => items.get(segment.parse::<usize>().ok()?),
                _ => None,
            })
            .unwrap_or(&Value::Null);
        self.value.matches(found, self.ignore_case)
    }
}

/// A test on one value. An absent value is tested as null.
#[derive(Debug, Clone, PartialEq)]
pub enum ValueMatcher {
    Equals(Value),
    /// Both bounds are inclusive. Only numbers match.
    Range {
        at_least: Option<f64>,
        at_most: Option<f64>,
    },
    Version(VersionMatcher),
    IsPresent(bool),
    ArrayLength(Box<JsonPredicate>),
    /// Any element, or only the one at `index`.
    ArrayContains {
        predicate: Box<JsonPredicate>,
        index: Option<i64>,
    },
    StringBegins(String),
    StringEnds(String),
    StringContains(String),
}

impl ValueMatcher {
    pub fn parse(json: &Value) -> Result<Self> {
        let map = object(json)?;
        if let Some(expected) = map.get("equals") {
            return Ok(Self::Equals(expected.clone()));
        }
        let (at_least, at_most) = (optional(map, "at_least"), optional(map, "at_most"));
        if at_least.is_some() || at_most.is_some() {
            let bound = |value: Option<&Value>| {
                value
                    .map(|v| v.as_f64().ok_or_else(|| invalid("a number", v)))
                    .transpose()
            };
            return Ok(Self::Range {
                at_least: bound(at_least)?,
                at_most: bound(at_most)?,
            });
        }
        if let Some(constraint) = map.get("version_matches").or_else(|| map.get("version")) {
            return VersionMatcher::parse(&string(constraint)?).map(Self::Version);
        }
        if let Some(expected) = map.get("is_present") {
            return boolean(expected).map(Self::IsPresent);
        }
        // A matcher that names both of these is judged by its length alone.
        if let Some(predicate) = map.get("array_length") {
            return JsonPredicate::parse(predicate).map(|p| Self::ArrayLength(Box::new(p)));
        }
        if let Some(predicate) = map.get("array_contains") {
            return Ok(Self::ArrayContains {
                predicate: Box::new(JsonPredicate::parse(predicate)?),
                index: optional(map, "index").map(integer).transpose()?,
            });
        }
        if let Some(text) = map.get("string_begins") {
            return string(text).map(Self::StringBegins);
        }
        if let Some(text) = map.get("string_ends") {
            return string(text).map(Self::StringEnds);
        }
        if let Some(text) = map.get("string_contains") {
            return string(text).map(Self::StringContains);
        }
        Err(invalid("a known value matcher", json))
    }

    pub fn matches(&self, value: &Value, ignore_case: bool) -> bool {
        let on_strings = |expected: &str, test: fn(&str, &str) -> bool| {
            value
                .as_str()
                .is_some_and(|s| test(&fold(s, ignore_case), &fold(expected, ignore_case)))
        };
        match self {
            Self::Equals(expected) => json_equals(value, expected, ignore_case),
            Self::Range { at_least, at_most } => value.as_f64().is_some_and(|number| {
                at_least.is_none_or(|min| number >= min) && at_most.is_none_or(|max| number <= max)
            }),
            Self::Version(matcher) => value.as_str().is_some_and(|v| matcher.matches(v)),
            Self::IsPresent(expected) => value.is_null() != *expected,
            Self::ArrayLength(predicate) => value
                .as_array()
                .is_some_and(|items| predicate.matches(&items.len().into())),
            Self::ArrayContains { predicate, index } => {
                value.as_array().is_some_and(|items| match index {
                    Some(index) => usize::try_from(*index)
                        .ok()
                        .and_then(|index| items.get(index))
                        .is_some_and(|item| predicate.matches(item)),
                    None => items.iter().any(|item| predicate.matches(item)),
                })
            }
            Self::StringBegins(prefix) => on_strings(prefix, |s, prefix| s.starts_with(prefix)),
            Self::StringEnds(suffix) => on_strings(suffix, |s, suffix| s.ends_with(suffix)),
            Self::StringContains(part) => on_strings(part, |s, part| s.contains(part)),
        }
    }
}

/// Deep equality in which `1` equals `1.0`.
fn json_equals(a: &Value, b: &Value, ignore_case: bool) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a == b || a.as_f64() == b.as_f64(),
        (Value::String(a), Value::String(b)) => fold(a, ignore_case) == fold(b, ignore_case),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| json_equals(a, b, ignore_case))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, a)| b.get(k).is_some_and(|b| json_equals(a, b, ignore_case)))
        }
        _ => a == b,
    }
}

fn fold(text: &str, ignore_case: bool) -> Cow<'_, str> {
    if !ignore_case {
        return Cow::Borrowed(text);
    }
    let unaccented = text.nfd().filter(|c| !is_combining_mark(*c));
    Cow::Owned(unaccented.flat_map(char::to_lowercase).collect())
}
