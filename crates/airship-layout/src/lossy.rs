//! Serde helpers that keep one bad value from discarding its neighbours.

use indexmap::IndexMap;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Decodes a field, or its default when the value has the wrong shape.
pub(crate) fn field<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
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
