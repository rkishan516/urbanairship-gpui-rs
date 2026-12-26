//! Identifiers as the Web SDK takes them. It writes whatever stands there into a string, also null
//! and nothing at all.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::lossy;

/// The name of whatever has no identifier.
const UNDEFINED: &str = "undefined";

pub(crate) fn undefined() -> String {
    UNDEFINED.into()
}

pub(crate) fn text_of<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(
        match lossy::with_whole_numbers(Value::deserialize(deserializer)?) {
            Value::String(text) => text,
            other => other.to_string(),
        },
    )
}

/// Whether the layout has an identifier there, if only an empty one.
pub(crate) fn is_given(name: &str) -> bool {
    name != UNDEFINED
}

/// Whether contexts and the state tell of something with this name. An empty identifier and null
/// count as none there.
pub(crate) fn is_told_in_contexts(name: &str) -> bool {
    !matches!(name, "" | "null" | UNDEFINED)
}
