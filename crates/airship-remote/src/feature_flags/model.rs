//! The `feature_flags` payload as sent by Airship.

use airship_audience::Audience;
use airship_core::{
    clock::parse_iso8601,
    seams::{RemoteDataInfo, RemoteDataSnapshot},
};
use serde::Deserialize;
use serde_json::Value;

use crate::json::{items, lenient_default, lenient_items, lenient_option};

/// One listed version of a flag. Several rows may share a name, each for its own audience.
#[derive(Debug, Clone)]
pub(super) struct Row {
    pub flag_id: String,
    pub last_updated: String,
    pub created_ms: i64,
    pub flag: FlagInfo,
    pub info: RemoteDataInfo,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct FlagInfo {
    pub name: String,
    #[serde(flatten)]
    pub resolution: Resolution,
    #[serde(default)]
    pub reporting_metadata: Value,
    #[serde(default)]
    pub audience_selector: Option<Audience>,
    #[serde(default)]
    pub compound_audience: Option<Audience>,
    #[serde(default)]
    pub time_criteria: Option<TimeCriteria>,
    /// Also applies to a deferred flag whose response has none.
    #[serde(default)]
    pub variables: Option<Variables>,
    #[serde(default, deserialize_with = "lenient_default")]
    pub evaluation_options: EvaluationOptions,
    #[serde(default)]
    pub control: Option<Control>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum Resolution {
    Static,
    Deferred { deferred: DeferredInfo },
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct DeferredInfo {
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct TimeCriteria {
    #[serde(default)]
    start_timestamp: Option<i64>,
    #[serde(default)]
    end_timestamp: Option<i64>,
}

impl TimeCriteria {
    pub fn includes(&self, now_ms: i64) -> bool {
        self.start_timestamp.is_none_or(|start| start <= now_ms)
            && self.end_timestamp.is_none_or(|end| now_ms < end)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum Variables {
    Fixed {
        #[serde(default)]
        data: Option<Value>,
    },
    Variant {
        #[serde(deserialize_with = "lenient_items")]
        variants: Vec<Variant>,
    },
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Variant {
    #[serde(default)]
    pub audience_selector: Option<Audience>,
    #[serde(default)]
    pub compound_audience: Option<Audience>,
    #[serde(default)]
    pub reporting_metadata: Value,
    #[serde(default)]
    pub data: Option<Value>,
}

/// A holdout group: people who are left out so that the effect of the flag can be measured.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Control {
    /// Everyone when it is missing.
    #[serde(rename = "compound_audience", default)]
    pub audience: Option<Audience>,
    #[serde(default)]
    pub reporting_metadata: Value,
    #[serde(flatten)]
    pub effect: ControlEffect,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ControlEffect {
    /// Turns the flag off.
    Flag,
    /// Keeps the flag on with these variables.
    Variables {
        #[serde(default)]
        data: Option<Value>,
    },
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct EvaluationOptions {
    #[serde(deserialize_with = "lenient_default")]
    pub disallow_stale_value: bool,
    /// How long to keep a deferred answer, in milliseconds.
    #[serde(deserialize_with = "lenient_option")]
    pub ttl: Option<u64>,
}

#[derive(Deserialize)]
struct WireRow {
    flag_id: String,
    #[serde(default, deserialize_with = "lenient_option")]
    created: Option<String>,
    #[serde(default)]
    last_updated: String,
    flag: FlagInfo,
}

/// Every row for `name`, in listing order.
pub(super) fn rows(snapshot: &RemoteDataSnapshot, name: &str) -> Vec<Row> {
    snapshot
        .of_type("feature_flags")
        .flat_map(|payload| {
            items::<WireRow>(&payload.data["feature_flags"])
                .into_iter()
                .filter(|row| row.flag.name == name)
                .map(|row| Row {
                    created_ms: row
                        .created
                        .and_then(|created| parse_iso8601(&created))
                        .unwrap_or(payload.timestamp_ms),
                    flag_id: row.flag_id,
                    last_updated: row.last_updated,
                    flag: row.flag,
                    info: payload.info.clone(),
                })
        })
        .collect()
}
