//! Typed reads of optional members in server JSON. Null counts as absent.

use airship_core::{Error, Result};
use serde_json::{Map, Value};

pub(crate) type Object = Map<String, Value>;

pub(crate) fn object(json: &Value) -> Result<&Object> {
    json.as_object().ok_or_else(|| invalid("an object", json))
}

pub(crate) fn optional<'a>(map: &'a Object, key: &str) -> Option<&'a Value> {
    map.get(key).filter(|value| !value.is_null())
}

pub(crate) fn required<'a>(map: &'a Object, key: &str) -> Result<&'a Value> {
    optional(map, key).ok_or_else(|| Error::InvalidValue(format!("`{key}` is missing")))
}

pub(crate) fn boolean(json: &Value) -> Result<bool> {
    json.as_bool().ok_or_else(|| invalid("a boolean", json))
}

pub(crate) fn integer(json: &Value) -> Result<i64> {
    json.as_i64().ok_or_else(|| invalid("an integer", json))
}

pub(crate) fn unsigned(json: &Value) -> Result<u64> {
    json.as_u64()
        .ok_or_else(|| invalid("a non-negative integer", json))
}

pub(crate) fn string(json: &Value) -> Result<String> {
    json.as_str()
        .map(str::to_owned)
        .ok_or_else(|| invalid("a string", json))
}

pub(crate) fn strings(json: &Value) -> Result<Vec<String>> {
    list(json, string)
}

pub(crate) fn list<T>(json: &Value, parse: impl FnMut(&Value) -> Result<T>) -> Result<Vec<T>> {
    json.as_array()
        .ok_or_else(|| invalid("a list", json))?
        .iter()
        .map(parse)
        .collect()
}

pub(crate) fn invalid(expected: &str, found: &Value) -> Error {
    Error::InvalidValue(format!("expected {expected}, found {found}"))
}
