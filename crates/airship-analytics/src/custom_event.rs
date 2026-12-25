use std::fmt::Write;

use airship_core::{Error, Result, clock::parse_iso8601};
use serde_json::{Map, Number, Value, json};
use sha2::{Digest, Sha256};

pub(crate) const EVENT_TYPE: &str = "enhanced_custom_event";

const MAX_LENGTH: usize = 255;
const DEFAULT_INTERACTION_TYPE: &str = "url";
const MAX_PROPERTIES_LENGTH: usize = 32_768;
const MICROS: f64 = 1_000_000.0;

/// Something the application's user did, named and optionally valued by the application.
///
/// ```
/// use airship_analytics::CustomEvent;
///
/// let event = CustomEvent::new("ate_food")
///     .value(34.5)
///     .property("breakfast", "pancakes");
/// assert!(event.validate().is_ok());
/// ```
///
/// Send it with [`Analytics::track`](crate::Analytics::track). Lengths count UTF-16 units, as
/// Airship does.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomEvent {
    name: String,
    value: Option<f64>,
    properties: Map<String, Value>,
    transaction_id: Option<String>,
    interaction_type: Option<String>,
    interaction_id: Option<String>,
    template: Option<Template>,
}

/// Rules an event picks up from the template that made it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Template {
    /// Adds `ltv: true` when the event has a non-zero value.
    pub counts_toward_lifetime_value: bool,
    pub boolean_property: Option<&'static str>,
    pub date_property: Option<&'static str>,
}

impl CustomEvent {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: None,
            properties: Map::new(),
            transaction_id: None,
            interaction_type: None,
            interaction_id: None,
            template: None,
        }
    }

    pub(crate) fn from_template(
        name: &str,
        template: Template,
        properties: Map<String, Value>,
    ) -> Self {
        Self {
            properties,
            template: Some(template),
            ..Self::new(name)
        }
    }

    /// Reads the `{name, value, properties}` payload of a push or in-app event action.
    pub fn from_action(payload: &Value) -> Result<Self> {
        let name = payload["name"]
            .as_str()
            .ok_or_else(|| Error::InvalidValue("event action has no name".into()))?;
        let mut event = Self::new(name);
        event.value = match &payload["value"] {
            Value::Null => None,
            Value::String(text) if text.is_empty() => None,
            value => Some(
                value
                    .as_f64()
                    .or_else(|| value.as_str()?.trim().parse().ok())
                    .ok_or_else(|| {
                        Error::InvalidValue("event action value is not a number".into())
                    })?,
            ),
        };
        if let Value::Object(properties) = &payload["properties"] {
            event.properties = properties.clone();
        }
        Ok(event)
    }

    pub fn value(mut self, value: f64) -> Self {
        self.value = Some(value);
        self
    }

    pub fn property(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.properties.insert(key.into(), value.into());
        self
    }

    /// Adds several properties, replacing those that share a key.
    pub fn properties(mut self, properties: Map<String, Value>) -> Self {
        self.properties.extend(properties);
        self
    }

    /// Events with the same transaction id are grouped in reports.
    pub fn transaction_id(mut self, id: impl Into<String>) -> Self {
        self.transaction_id = Some(id.into());
        self
    }

    /// What the user was interacting with, such as `("url", "myapp://cart")`. Sets both
    /// [`interaction_type`](Self::interaction_type) and [`interaction_id`](Self::interaction_id).
    pub fn interaction(self, kind: impl Into<String>, id: impl Into<String>) -> Self {
        self.interaction_type(kind).interaction_id(id)
    }

    /// The kind of thing the user was interacting with. Without one, an event that has an
    /// interaction id reports `url`.
    pub fn interaction_type(mut self, kind: impl Into<String>) -> Self {
        self.interaction_type = Some(kind.into());
        self
    }

    /// The thing the user was interacting with. Without one, the event reports the address the
    /// application last gave to [`Analytics::set_url`](crate::Analytics::set_url), as the Web SDK
    /// reports the address of the page.
    ///
    /// Ids over 255 characters are shortened and suffixed with a hash.
    pub fn interaction_id(mut self, id: impl Into<String>) -> Self {
        self.interaction_id = Some(shorten(id.into()));
        self
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Runs the checks that [`Analytics::track`](crate::Analytics::track) runs.
    pub fn validate(&self) -> Result<()> {
        if self.name.is_empty() {
            return Err(Error::Validation("event name is required".into()));
        }
        check_length("event name", &self.name)?;
        if let Some(id) = &self.transaction_id {
            check_length("transaction id", id)?;
        }
        if let Some(kind) = &self.interaction_type {
            check_length("interaction type", kind)?;
        }
        if self.value.is_some_and(|value| !value.is_finite()) {
            return Err(Error::Validation(
                "event value must be a finite number".into(),
            ));
        }
        for (key, value) in &self.properties {
            check_property(key, value)?;
        }
        if let Some(template) = &self.template {
            template.validate(&self.properties)?;
        }
        let encoded = Value::Object(self.resolved_properties()).to_string();
        let length = utf16_len(&encoded);
        if length > MAX_PROPERTIES_LENGTH {
            return Err(Error::Validation(format!(
                "properties are {length} characters as JSON, over the limit of {MAX_PROPERTIES_LENGTH}"
            )));
        }
        Ok(())
    }

    fn resolved_properties(&self) -> Map<String, Value> {
        let mut properties = self.properties.clone();
        let earns = self.value.is_some_and(|value| value != 0.0);
        if earns
            && self
                .template
                .is_some_and(|t| t.counts_toward_lifetime_value)
        {
            properties.insert("ltv".into(), true.into());
        }
        properties
    }

    /// The fields of the report that come from the event itself. `url` is where the user is, if
    /// the application said so.
    pub(crate) fn data(&self, url: Option<&str>) -> Map<String, Value> {
        let mut data = Map::new();
        data.insert("event_name".into(), self.name.clone().into());
        if let Some(value) = self.value {
            data.insert(
                "event_value".into(),
                ((value * MICROS).round() as i64).into(),
            );
        }
        data.insert("properties".into(), self.resolved_properties().into());
        let id = self.interaction_id.clone();
        let id = id.or_else(|| url.map(|url| shorten(url.to_owned())));
        let kind = self.interaction_type.clone();
        let kind = kind.or_else(|| id.is_some().then(|| DEFAULT_INTERACTION_TYPE.to_owned()));
        if let Some(id) = id {
            data.insert("interaction_id".into(), id.into());
        }
        if let Some(kind) = kind {
            data.insert("interaction_type".into(), kind.into());
        }
        if let Some(id) = &self.transaction_id {
            data.insert("transaction_id".into(), id.clone().into());
        }
        data
    }
}

impl Template {
    fn validate(&self, properties: &Map<String, Value>) -> Result<()> {
        if let Some(key) = self.boolean_property
            && properties.get(key).is_some_and(|value| !value.is_boolean())
        {
            return Err(Error::Validation(format!(
                "property `{key}` must be a boolean"
            )));
        }
        if let Some(key) = self.date_property
            && let Some(value) = properties.get(key)
            && !value.as_str().is_some_and(is_iso_date)
        {
            return Err(Error::Validation(format!(
                "property `{key}` must be an ISO 8601 date"
            )));
        }
        Ok(())
    }
}

/// The value a reported custom event carries, back in the application's units.
pub(crate) fn reported_value(data: &Map<String, Value>) -> Option<f64> {
    data.get("event_value")?
        .as_f64()
        .map(|micros| micros / MICROS)
}

/// The form trigger predicates match: as reported, but with the value in the application's units.
pub(crate) fn predicate_body(data: &Map<String, Value>) -> Value {
    let mut body = json!({
        "event_name": data.get("event_name"),
        "properties": data.get("properties"),
    });
    if let Some(value) = reported_value(data) {
        body["event_value"] = number(value);
    }
    for key in ["interaction_id", "interaction_type", "transaction_id"] {
        if let Some(value) = data.get(key) {
            body[key] = value.clone();
        }
    }
    body
}

/// Whole numbers become JSON integers, so a predicate for `5` matches a value of `5.0`.
fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < i64::MAX as f64 {
        return (value as i64).into();
    }
    Number::from_f64(value).map_or(Value::Null, Value::Number)
}

fn check_property(key: &str, value: &Value) -> Result<()> {
    match value {
        Value::String(text) => check_length(&format!("property `{key}`"), text),
        Value::Number(_) | Value::Bool(_) | Value::Array(_) => Ok(()),
        Value::Null | Value::Object(_) => Err(Error::Validation(format!(
            "property `{key}` must be a string, number, boolean or array"
        ))),
    }
}

pub(crate) fn check_length(what: &str, text: &str) -> Result<()> {
    if utf16_len(text) > MAX_LENGTH {
        return Err(Error::Validation(format!(
            "{what} is over the limit of {MAX_LENGTH} characters"
        )));
    }
    Ok(())
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_iso_date(text: &str) -> bool {
    parse_iso8601(text).is_some() || parse_iso8601(&format!("{text}T00:00:00")).is_some()
}

fn shorten(id: String) -> String {
    if utf16_len(&id) <= MAX_LENGTH {
        return id;
    }
    let mut short = String::new();
    let mut length = 0;
    for c in id.chars() {
        length += c.len_utf16();
        if length > 230 {
            break;
        }
        short.push(c);
    }
    short.push_str("...");
    for byte in &Sha256::digest(id.as_bytes())[..10] {
        let _ = write!(short, "{byte:02x}");
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_carries_micros_and_only_the_fields_that_were_set() {
        let event = CustomEvent::new("ate_food").value(99.99);
        assert_eq!(
            Value::Object(event.data(None)),
            json!({"event_name": "ate_food", "event_value": 99_990_000, "properties": {}})
        );
        let event = CustomEvent::new("ate_food")
            .value(-1.5)
            .property("breakfast", "pancakes")
            .property("tags", json!(["a", "b"]))
            .transaction_id("t-1")
            .interaction("url", "myapp://cart");
        assert_eq!(
            Value::Object(event.data(None)),
            json!({
                "event_name": "ate_food",
                "event_value": -1_500_000,
                "properties": {"breakfast": "pancakes", "tags": ["a", "b"]},
                "interaction_id": "myapp://cart",
                "interaction_type": "url",
                "transaction_id": "t-1",
            })
        );
    }

    #[test]
    fn lengths_are_limited_in_utf16_units() {
        assert!(CustomEvent::new("a".repeat(255)).validate().is_ok());
        assert!(CustomEvent::new("a".repeat(256)).validate().is_err());
        assert!(CustomEvent::new("\u{1F600}".repeat(127)).validate().is_ok());
        assert!(
            CustomEvent::new("\u{1F600}".repeat(128))
                .validate()
                .is_err()
        );
        assert!(CustomEvent::new("").validate().is_err());

        let long = "x".repeat(256);
        let event = CustomEvent::new("e");
        assert!(
            event
                .clone()
                .transaction_id(long.clone())
                .validate()
                .is_err()
        );
        assert!(
            event
                .clone()
                .interaction(long.clone(), "id")
                .validate()
                .is_err()
        );
        assert!(event.property("p", long).validate().is_err());
    }

    #[test]
    fn values_and_property_types_are_checked() {
        let event = CustomEvent::new("e");
        assert!(event.clone().value(f64::NAN).validate().is_err());
        assert!(event.clone().value(f64::INFINITY).validate().is_err());
        assert!(event.clone().property("p", Value::Null).validate().is_err());
        assert!(
            event
                .clone()
                .property("p", json!({"a": 1}))
                .validate()
                .is_err()
        );
        assert!(
            event
                .clone()
                .property("p", 1)
                .property("q", true)
                .validate()
                .is_ok()
        );

        // `{"p":["..."]}` adds ten characters around the text.
        let fits = json!(["x".repeat(32_768 - 10)]);
        let over = json!(["x".repeat(32_768 - 9)]);
        assert!(event.clone().property("p", fits).validate().is_ok());
        assert!(event.property("p", over).validate().is_err());
    }

    #[test]
    fn long_interaction_ids_are_shortened_with_a_hash() {
        let id = "a".repeat(300);
        let event = CustomEvent::new("e").interaction("url", id);
        assert!(event.validate().is_ok());
        let data = event.data(None);
        let short = data["interaction_id"].as_str().unwrap();
        // sha256 of 300 times "a", computed with coreutils.
        assert_eq!(short, format!("{}...{}", "a".repeat(230), HASH_OF_300_A));
    }

    #[test]
    fn an_interaction_id_of_the_app_is_whole_up_to_255_characters() {
        let sent = |id: String| {
            let event = CustomEvent::new("app_opened").interaction_id(id);
            assert!(event.validate().is_ok());
            event.data(None)["interaction_id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(sent("a".repeat(255)), "a".repeat(255));
        let just_over = sent("a".repeat(256));
        assert!(just_over.starts_with(&format!("{}...", "a".repeat(230))));
        assert_eq!(just_over.len(), 253);
        // The cut falls into an emoji. The web keeps half of it, which Rust cannot hold.
        let split = sent(format!("{}\u{1F600}{}", "a".repeat(229), "b".repeat(30)));
        assert!(split.starts_with(&format!("{}...", "a".repeat(229))));
        assert_eq!(split.len(), 252);
    }

    const HASH_OF_300_A: &str = "9835fa6bf4e20a9b9ea8";

    #[test]
    fn action_payloads_coerce_numeric_text() {
        let event =
            CustomEvent::from_action(&json!({"name": "n", "value": "1.5", "properties": {"a": 1}}))
                .unwrap();
        assert_eq!(event, CustomEvent::new("n").value(1.5).property("a", 1));
        assert!(CustomEvent::from_action(&json!({"value": 1})).is_err());
        assert!(CustomEvent::from_action(&json!({"name": "n", "value": "lots"})).is_err());
    }
}
