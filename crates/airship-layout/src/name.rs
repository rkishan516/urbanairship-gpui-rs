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
    given(deserializer).map(text)
}

/// Tells null from nothing at all.
pub(crate) fn given<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

pub(crate) fn text(identifier: Option<Value>) -> String {
    match identifier.map(lossy::with_whole_numbers) {
        None => undefined(),
        Some(Value::String(text)) => text,
        Some(other) => other.to_string(),
    }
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
