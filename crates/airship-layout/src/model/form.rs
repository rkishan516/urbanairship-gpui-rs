//! Attribute names, channel registrations and validation settings of forms.

use indexmap::IndexMap;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use super::outcome::Outcomes;
use crate::lossy;
use crate::predicate::{Predicate, value_at};

/// Where an input's answer is stored: on the channel, the contact or both.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct AttributeName {
    #[serde(deserialize_with = "lossy::field")]
    pub channel: Option<String>,
    #[serde(deserialize_with = "lossy::field")]
    pub contact: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AttributeValue {
    Text(String),
    Number(f64),
}

impl AttributeValue {
    pub fn from_json(value: &Value) -> Option<Self> {
        match value {
            Value::String(text) => Some(Self::Text(text.clone())),
            Value::Number(number) => number.as_f64().map(Self::Number),
            _ => None,
        }
    }
}

/// When a form checks its inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ValidationMode {
    /// After every change.
    #[default]
    Immediate,
    /// When a button asks for it.
    OnDemand,
}

impl<'de> Deserialize<'de> for ValidationMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            r#type: String,
        }
        Ok(match Wire::deserialize(deserializer)?.r#type.as_str() {
            "on_demand" => Self::OnDemand,
            _ => Self::Immediate,
        })
    }
}

/// Validation settings shared by all inputs.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Validation {
    #[serde(deserialize_with = "lossy::field")]
    pub required: bool,
    #[serde(deserialize_with = "signal_outcomes")]
    pub on_edit: Outcomes,
    #[serde(deserialize_with = "signal_outcomes")]
    pub on_valid: Outcomes,
    #[serde(deserialize_with = "signal_outcomes")]
    pub on_error: Outcomes,
}

/// A validation signal or a state trigger runs `outcomes`, or else `state_actions`. Its `actions`,
/// `behaviors` and `button_click` do nothing on web.
pub(super) fn signal_outcomes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Outcomes, D::Error> {
    let Value::Object(mut signal) = Value::deserialize(deserializer)? else {
        return Ok(Outcomes::default());
    };
    signal.retain(|key, _| matches!(key.as_str(), "outcomes" | "state_actions"));
    Outcomes::deserialize(Value::Object(signal)).map_err(D::Error::custom)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmailOptIn {
    DoubleOptIn,
    Commercial,
    Transactional,
}

/// How to register an email address that a form collects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmailRegistration {
    #[serde(rename = "type")]
    pub opt_in: EmailOptIn,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commercial_opted_in: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_tracking_opted_in: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click_tracking_opted_in: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub properties: Option<Map<String, Value>>,
}

/// How to register a phone number that a form collects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SmsRegistration {
    OptIn { sender_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SmsLocale {
    /// Two letter country code.
    pub country_code: String,
    /// Calling code with its plus sign, for example `+1`.
    pub prefix: String,
    #[serde(default, deserialize_with = "lossy::field")]
    pub registration: Option<SmsRegistration>,
}

/// Changes to registrations that depend on the view state at submit time.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct RegistrationOverrides {
    #[serde(default, deserialize_with = "lossy::list")]
    pub email: Vec<EmailOverride>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EmailOverride {
    /// Absent applies to every email input.
    pub input_id: Option<String>,
    pub when_state_matches: Predicate,
    pub registration: EmailPatch,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EmailPatch {
    #[serde(default, rename = "type", deserialize_with = "lossy::field")]
    pub opt_in: Option<EmailOptIn>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub commercial_opted_in: Option<PatchValue>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub open_tracking_opted_in: Option<PatchValue>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub click_tracking_opted_in: Option<PatchValue>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub properties: Option<PropertiesPatch>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PropertiesPatch {
    #[serde(default, deserialize_with = "lossy::map")]
    pub set: IndexMap<String, PatchValue>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PatchValue {
    Value {
        value: Value,
    },
    /// Read from the view state.
    State {
        scope: Vec<String>,
    },
}

impl PatchValue {
    fn resolve<'a>(&'a self, state: &'a Value) -> Option<&'a Value> {
        let value = match self {
            Self::Value { value } => value,
            Self::State { scope } => value_at(state, scope),
        };
        (!value.is_null()).then_some(value)
    }
}

impl RegistrationOverrides {
    /// Applies the matching overrides in order. Returns `None` when no opt-in
    /// type is known at the end, which means the address is not registered.
    pub fn resolve_email(
        &self,
        input_id: &str,
        base: Option<&EmailRegistration>,
        state: &Value,
    ) -> Option<EmailRegistration> {
        let mut opt_in = base.map(|it| it.opt_in);
        let mut merged = base.cloned().unwrap_or(EmailRegistration {
            opt_in: EmailOptIn::DoubleOptIn,
            commercial_opted_in: None,
            open_tracking_opted_in: None,
            click_tracking_opted_in: None,
            properties: None,
        });
        for item in &self.email {
            if item.input_id.as_deref().is_some_and(|it| it != input_id)
                || !item.when_state_matches.matches(state)
            {
                continue;
            }
            let patch = &item.registration;
            opt_in = patch.opt_in.or(opt_in);
            let flag = |patch: &Option<PatchValue>, slot: &mut Option<bool>| {
                let value = patch.as_ref().and_then(|it| it.resolve(state));
                *slot = value.and_then(Value::as_bool).or(*slot);
            };
            flag(&patch.commercial_opted_in, &mut merged.commercial_opted_in);
            flag(
                &patch.open_tracking_opted_in,
                &mut merged.open_tracking_opted_in,
            );
            flag(
                &patch.click_tracking_opted_in,
                &mut merged.click_tracking_opted_in,
            );
            if let Some(changes) = &patch.properties {
                let properties = merged.properties.get_or_insert_default();
                for key in &changes.remove {
                    properties.shift_remove(key);
                }
                for (key, value) in &changes.set {
                    if let Some(value) = value.resolve(state) {
                        properties.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        merged.opt_in = opt_in?;
        merged.commercial_opted_in = match merged.opt_in {
            EmailOptIn::Commercial => Some(merged.commercial_opted_in.unwrap_or(false)),
            EmailOptIn::DoubleOptIn | EmailOptIn::Transactional => None,
        };
        Some(merged)
    }
}
