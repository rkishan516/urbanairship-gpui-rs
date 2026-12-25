//! Values of the app written into JavaScript.

use serde_json::Value;

/// `value` as JavaScript source that cannot end the `<script>` element or the line it is in.
pub(crate) fn literal(value: &Value) -> String {
    value
        .to_string()
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}
