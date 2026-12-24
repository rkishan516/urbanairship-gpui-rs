//! Lenient readers for server JSON, where one bad item must not cost its neighbours.

use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;

/// Parses each array element on its own and drops the ones that do not fit.
/// Anything other than an array counts as empty.
pub(crate) fn items<T: DeserializeOwned>(value: &Value) -> Vec<T> {
    let Some(values) = value.as_array() else {
        return Vec::new();
    };
    values
        .iter()
        .filter_map(|value| {
            T::deserialize(value)
                .inspect_err(|error| tracing::warn!(%error, "skipped a malformed remote data item"))
                .ok()
        })
        .collect()
}

pub(crate) fn lenient_items<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(items(&Value::deserialize(deserializer)?))
}

/// Reads an optional member as absent when it has the wrong shape.
pub(crate) fn lenient_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(T::deserialize(Value::deserialize(deserializer)?).ok())
}

/// Reads an optional member as its default when it is null or has the wrong shape.
pub(crate) fn lenient_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    Ok(lenient_option(deserializer)?.unwrap_or_default())
}
