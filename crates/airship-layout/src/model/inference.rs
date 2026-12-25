//! What a text input asks of a model that the app runs. The format, the rules
//! for the shape of an answer and the rules for what is reported follow the
//! Airship Android SDK (Apache-2.0).

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use crate::lossy;

/// The `ai_inference` of a text input. The Web SDK does not read it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AiInference {
    /// What to derive from the text that the user typed.
    pub prompt: String,
    pub output_schema: OutputSchema,
    /// Facts for the model, in the order of the layout.
    #[serde(default, deserialize_with = "lossy::list")]
    pub additional_context: Vec<AiContext>,
    /// About the place of the input. They are no part of the prompt, and the
    /// app decides what it does with them.
    #[serde(default, deserialize_with = "lossy::map")]
    pub subject_hints: IndexMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AiContext {
    pub content: String,
    /// A model that is short of room drops the highest numbers first.
    #[serde(default, deserialize_with = "lossy::field")]
    pub priority: f64,
}

/// The shape of an answer, in JSON Schema with the types `string` (which may
/// have an `enum`), `boolean`, `integer`, `number`, `object` and `array`.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputSchema(Value);

/// Marks the parts of an answer that a form result may carry.
const REPORTED: &str = "x-ua-report-property";

impl<'de> Deserialize<'de> for OutputSchema {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let schema = Value::deserialize(deserializer)?;
        if is_schema(&schema) {
            Ok(Self(schema))
        } else {
            Err(serde::de::Error::custom("not a schema of a known type"))
        }
    }
}

impl OutputSchema {
    /// The schema as the layout has it, for the model.
    pub fn as_json(&self) -> &Value {
        &self.0
    }

    /// Whether `output` has the shape. Keys that the schema does not name are
    /// fine, and so is a property that is not required and absent or null.
    pub fn accepts(&self, output: &Value) -> bool {
        accepts(&self.0, output)
    }

    /// The part of `output` that may leave the device. A value is reported
    /// when its schema and every schema around it carries
    /// `"x-ua-report-property": true`. A property that is null is left out.
    pub fn reportable(&self, output: &Value) -> Option<Value> {
        reportable(&self.0, output)
    }
}

/// Present and not null, which a serializer may write for an absent key.
fn present<'a>(schema: &'a Value, key: &str) -> Option<&'a Value> {
    schema.get(key).filter(|it| !it.is_null())
}

fn properties(schema: &Value) -> Option<&Map<String, Value>> {
    present(schema, "properties")?.as_object()
}

fn is_schema(schema: &Value) -> bool {
    let is_list_of_strings = |key| {
        present(schema, key).is_none_or(|it| {
            it.as_array()
                .is_some_and(|it| it.iter().all(Value::is_string))
        })
    };
    let has_text = |key| present(schema, key).is_none_or(Value::is_string);
    let is_known = match schema.get("type").and_then(Value::as_str) {
        Some("string") => is_list_of_strings("enum"),
        Some("boolean" | "integer" | "number") => true,
        Some("object") => {
            let are_schemas = present(schema, "properties")
                .is_none_or(|it| it.as_object().is_some_and(|it| it.values().all(is_schema)));
            are_schemas && is_list_of_strings("required")
        }
        Some("array") => schema.get("items").is_some_and(is_schema),
        _ => false,
    };
    is_known && has_text("description")
}

fn accepts(schema: &Value, output: &Value) -> bool {
    match schema["type"].as_str() {
        Some("string") => output.as_str().is_some_and(|text| {
            present(schema, "enum")
                .and_then(Value::as_array)
                .is_none_or(|choices| choices.iter().any(|it| it.as_str() == Some(text)))
        }),
        Some("boolean") => output.is_boolean(),
        Some("integer") => output.as_f64().is_some_and(|it| it.fract() == 0.),
        Some("number") => output.is_number(),
        Some("object") => output.as_object().is_some_and(|entries| {
            let given = |name: &str| entries.get(name).filter(|it| !it.is_null());
            let has_required = present(schema, "required")
                .and_then(Value::as_array)
                .is_none_or(|names| names.iter().all(|it| it.as_str().and_then(given).is_some()));
            let fit = properties(schema).is_none_or(|properties| {
                properties
                    .iter()
                    .all(|(name, schema)| given(name).is_none_or(|it| accepts(schema, it)))
            });
            has_required && fit
        }),
        Some("array") => output
            .as_array()
            .is_some_and(|items| items.iter().all(|it| accepts(&schema["items"], it))),
        _ => false,
    }
}

fn reportable(schema: &Value, output: &Value) -> Option<Value> {
    if schema[REPORTED] != true {
        return None;
    }
    match schema["type"].as_str()? {
        "object" => {
            let entries = output.as_object()?;
            let kept: Map<_, _> = properties(schema)?
                .iter()
                .filter_map(|(name, schema)| {
                    let given = entries.get(name).filter(|it| !it.is_null())?;
                    Some((name.clone(), reportable(schema, given)?))
                })
                .collect();
            (!kept.is_empty()).then(|| kept.into())
        }
        "array" => {
            let kept: Vec<_> = output
                .as_array()?
                .iter()
                .filter_map(|it| reportable(&schema["items"], it))
                .collect();
            (!kept.is_empty()).then(|| kept.into())
        }
        _ => Some(output.clone()),
    }
}
