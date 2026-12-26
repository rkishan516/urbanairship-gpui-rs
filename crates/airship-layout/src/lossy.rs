//! Serde helpers that keep one bad value from discarding its neighbours.

use indexmap::IndexMap;
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

/// Decodes a field, or its default when the value has the wrong shape.
pub(crate) fn field<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// Decodes an object that says in `type` what it is. One that says none of the `known` names counts
/// as `otherwise`, and so does any other value but null.
pub(crate) fn tagged<'de, D, T>(
    deserializer: D,
    known: &[&str],
    otherwise: &str,
) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let mut value = match Value::deserialize(deserializer)? {
        value @ (Value::Null | Value::Object(_)) => value,
        _ => Value::Object(Map::new()),
    };
    if let Value::Object(object) = &mut value {
        let stated = object.get("type").and_then(Value::as_str);
        if !stated.is_some_and(|it| known.contains(&it)) {
            object.insert("type".into(), otherwise.into());
        }
    }
    serde_json::from_value(value).map_err(D::Error::custom)
}

/// Decodes an array and drops the items that do not decode.
pub(crate) fn list<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(items(Value::deserialize(deserializer)?).unwrap_or_default())
}

/// Like [`list`], for fields where an absent array and an empty one differ.
pub(crate) fn optional_list<'de, D, T>(deserializer: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(items(Value::deserialize(deserializer)?))
}

/// Decodes an object and drops the entries that do not decode.
pub(crate) fn map<'de, D, T>(deserializer: D) -> Result<IndexMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let Value::Object(object) = Value::deserialize(deserializer)? else {
        return Ok(IndexMap::new());
    };
    Ok(object
        .into_iter()
        .filter_map(|(key, value)| Some((key, serde_json::from_value(value).ok()?)))
        .collect())
}

/// Decodes an object of arrays, dropping bad items inside each array.
pub(crate) fn map_of_lists<'de, D, T>(deserializer: D) -> Result<IndexMap<String, Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let Value::Object(object) = Value::deserialize(deserializer)? else {
        return Ok(IndexMap::new());
    };
    Ok(object
        .into_iter()
        .filter_map(|(key, value)| Some((key, items(value)?)))
        .collect())
}

/// Writes `1.0` as `1`. JSON does not tell them apart, but serde does not
/// read the former as an integer, and reports would repeat it as it came.
pub(crate) fn with_whole_numbers(value: Value) -> Value {
    /// Up to here every whole number has an `f64` of its own.
    const LARGEST: f64 = 9_007_199_254_740_991.0;
    match value {
        Value::Number(number) => match number.as_f64() {
            Some(it) if number.is_f64() && it.fract() == 0.0 && it.abs() <= LARGEST => {
                (it as i64).into()
            }
            _ => number.into(),
        },
        Value::Array(items) => items.into_iter().map(with_whole_numbers).collect(),
        Value::Object(entries) => entries
            .into_iter()
            .map(|(key, value)| (key, with_whole_numbers(value)))
            .collect(),
        other => other,
    }
}

fn items<T: DeserializeOwned>(value: Value) -> Option<Vec<T>> {
    let Value::Array(values) = value else {
        return None;
    };
    Some(
        values
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect(),
    )
}
