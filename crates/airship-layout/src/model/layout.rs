//! The top of a layout document.

use std::sync::Arc;

use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use super::color::Palette;
use super::outcome::ActionsPayload;
use super::presentation::Presentation;
use super::view::{Unsupported, View, ViewKind};
use crate::environment::{Environment, EnvironmentConditionSelector};
use crate::lossy;

/// A scene, also called a Thomas layout.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AirshipLayout {
    #[serde(default = "first_version")]
    pub version: i64,
    pub presentation: Presentation,
    pub view: Arc<View>,
    /// Present when the host should keep the scene's state while the message
    /// is off screen, and give it back when it shows the message again.
    #[serde(default, rename = "options", deserialize_with = "restore_id")]
    pub restore_id: Option<String>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub content_description: ContentDescription,
    #[serde(default, deserialize_with = "lossy::field")]
    pub environment_state: EnvironmentState,
    #[serde(default, deserialize_with = "lossy::field")]
    pub references: References,
    /// Set for a scene made from a message in one of the older formats.
    #[serde(skip)]
    pub legacy: Option<LegacyBehavior>,
}

/// How an older message differs from a scene of the same looks. Its buttons
/// are reported only as the way the message was closed, not as taps.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LegacyBehavior {
    /// Run by a click on the message itself, which also closes it.
    pub tap_actions: Option<ActionsPayload>,
}

fn first_version() -> i64 {
    1
}

fn restore_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let options = Value::deserialize(d)?;
    Ok(options["state_restoration"]["restore_id"]
        .as_str()
        .map(str::to_owned))
}

/// Describes the message in words, for assistive technology and AI features.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ContentDescription {
    #[serde(deserialize_with = "lossy::field")]
    pub description: Option<String>,
    #[serde(deserialize_with = "lossy::list")]
    pub additional_context: Vec<ContextNote>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContextNote {
    pub content: String,
    #[serde(default, deserialize_with = "lossy::field")]
    pub priority: Option<f64>,
}

/// Named values chosen by the environment. The first match of a name wins.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct EnvironmentState {
    #[serde(deserialize_with = "lossy::map_of_lists")]
    pub conditions: IndexMap<String, Vec<EnvironmentConditionSelector>>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct References {
    #[serde(deserialize_with = "lossy::field")]
    pub colors: Palette,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LayoutError {
    #[error("layout version {0} is not supported")]
    UnsupportedVersion(i64),
    #[error("layout does not decode: {0}")]
    Malformed(String),
}

impl AirshipLayout {
    pub const SUPPORTED_VERSIONS: std::ops::RangeInclusive<i64> = 1..=2;

    /// Decodes a layout and rejects one that this version cannot show.
    ///
    /// A view that does not decode turns into [`ViewKind::Unsupported`] and
    /// leaves the rest of the layout intact.
    pub fn from_value(value: Value) -> Result<Self, LayoutError> {
        let value = lossy::with_whole_numbers(value);
        if let Some(version) = value["version"].as_i64()
            && !Self::SUPPORTED_VERSIONS.contains(&version)
        {
            return Err(LayoutError::UnsupportedVersion(version));
        }
        serde_json::from_value(value).map_err(|error| LayoutError::Malformed(error.to_string()))
    }

    /// The views whose place stays empty because this version cannot read them.
    pub fn unsupported_views(&self) -> Vec<&Unsupported> {
        let mut found = Vec::new();
        self.view.walk(&mut |view| {
            if let ViewKind::Unsupported(it) = &view.kind {
                found.push(it);
            }
        });
        found
    }

    /// Completes the host's environment with this layout's named conditions.
    /// Selectors and predicates only see those after this call.
    pub fn environment(&self, host: Environment) -> Environment {
        let conditions = self
            .environment_state
            .conditions
            .iter()
            .filter_map(|(name, selectors)| {
                let chosen = selectors.iter().find(|it| it.matches(&host))?;
                Some((name.clone(), chosen.value.clone()))
            })
            .collect();
        Environment { conditions, ..host }
    }
}
